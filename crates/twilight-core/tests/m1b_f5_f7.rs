use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use notify::event::{CreateKind, EventKind};
use notify::Event;
use tempfile::tempdir;
use twilight_core::library_view::{folder_summaries, index_letter_counts};
use twilight_core::ratings::{PreferencesService, RatingsService};
use twilight_core::scan_service::LibraryScanService;
use twilight_core::scanner::{
    LibraryScanner, ScanMode, ScanOptions, clear_all_exclusions, move_files_to_trash,
    remove_tracks_with_exclusion, restore_exclusion, sync_watcher_exclusions,
};
use twilight_core::settings::SettingsStore;
use twilight_core::tags::TagsService;
use twilight_core::watcher::LibraryWatcherService;
use twilight_db::identity::normalize_portable_library_path;
use twilight_db::library::{TrackInput, upsert_tracks};
use twilight_db::music_preferences::exclusions::{add_exclusion, list_exclusions};
use twilight_db::{PreferenceState, TwilightDb};

/// Writes a 100% silent zero-filled PCM WAV fixture (`amplitude = 0`, `freqHz = 0`).
fn write_silent_wav(path: &Path, seconds: u32) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let sample_rate = 8_000u32;
    let data_bytes = sample_rate * 2 * seconds.max(1);
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // mono
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    buf.resize(buf.len() + data_bytes as usize, 0u8);
    fs::write(path, buf).unwrap();
}

fn list_track_ids(db: &TwilightDb) -> Vec<String> {
    db.read(|c| {
        let mut st = c.prepare("SELECT id FROM tracks ORDER BY title ASC, id ASC")?;
        Ok(st
            .query_map([], |r| r.get(0))?
            .collect::<Result<Vec<String>, _>>()?)
    })
    .unwrap()
}

#[test]
fn scanner_prunes_newly_excluded_tracks_and_restores_on_unexclude() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Music");
    let keep_wav = root.join("Keep.wav");
    let excl_wav = root.join("ExcludeMe.wav");
    write_silent_wav(&keep_wav, 1);
    write_silent_wav(&excl_wav, 1);

    let db = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let watcher = LibraryWatcherService::start(Duration::from_millis(60), None).unwrap();
    watcher.apply_roots(std::slice::from_ref(&root)).unwrap();

    // Pass 1: both tracks indexed
    let pass1 = scanner
        .scan(&ScanOptions {
            roots: vec![root.clone()],
            mode: ScanMode::Incremental,
            reconcile_removals: true,
            ..Default::default()
        })
        .unwrap();
    assert!(pass1.errors.is_empty(), "{:?}", pass1.errors);
    assert_eq!(list_track_ids(&db).len(), 2);

    // Add exclusion in SQLite without deleting from tracks directly, sync watcher, and rescan
    // even with reconcile_removals = false: stale excluded track MUST be pruned!
    add_exclusion(&db, &excl_wav.to_string_lossy(), "user").unwrap();
    let synced = sync_watcher_exclusions(&db, &watcher, &[]).unwrap();
    assert_eq!(synced.len(), 1);
    assert_eq!(watcher.exclusions().len(), 1);

    let pass2 = scanner
        .scan(&ScanOptions {
            roots: vec![root.clone()],
            mode: ScanMode::Incremental,
            reconcile_removals: false,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(pass2.skipped_excluded, 1);
    assert_eq!(pass2.tracks_removed, 1);
    assert_eq!(list_track_ids(&db).len(), 1);
    // Physical file untouched on disk
    assert!(excl_wav.exists());

    // Restore exclusion and rescan -> excluded track is re-imported cleanly
    assert!(restore_exclusion(&db, Some(&watcher), &excl_wav.to_string_lossy()).unwrap());
    assert!(watcher.exclusions().is_empty());

    let pass3 = scanner
        .scan(&ScanOptions {
            roots: vec![root],
            mode: ScanMode::Incremental,
            reconcile_removals: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(pass3.tracks_upserted, 1);
    assert_eq!(list_track_ids(&db).len(), 2);
}

#[test]
fn remove_tracks_with_exclusion_and_clear_all_exclusions_sync_watcher() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Music");
    let wav_a = root.join("Alpha.wav");
    let wav_b = root.join("Beta.wav");
    write_silent_wav(&wav_a, 1);
    write_silent_wav(&wav_b, 1);

    let db = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let watcher = LibraryWatcherService::start(Duration::from_millis(60), None).unwrap();
    watcher.apply_roots(std::slice::from_ref(&root)).unwrap();

    scanner
        .scan(&ScanOptions {
            roots: vec![root.clone()],
            mode: ScanMode::Incremental,
            ..Default::default()
        })
        .unwrap();
    let ids = list_track_ids(&db);
    assert_eq!(ids.len(), 2);

    // Remove Alpha with exclusion and live watcher sync
    let alpha_id = ids[0].clone();
    let removed = remove_tracks_with_exclusion(
        &db,
        Some(&watcher),
        std::slice::from_ref(&alpha_id),
        true,
        "user",
    )
    .unwrap();
    assert_eq!(removed.removed_count, 1);
    assert_eq!(removed.excluded_paths.len(), 1);
    assert!(wav_a.exists()); // File stays on disk
    assert_eq!(watcher.exclusions().len(), 1);

    // Synthetic watcher event for excluded file must be ignored
    watcher.push_synthetic_event(Event {
        kind: EventKind::Create(CreateKind::File),
        paths: vec![wav_a.clone()],
        attrs: Default::default(),
    });
    std::thread::sleep(Duration::from_millis(180));
    assert!(watcher.drain_settled_changes().is_empty());

    // Clear all exclusions -> watcher updated, rescan re-imports Alpha
    assert_eq!(clear_all_exclusions(&db, Some(&watcher)).unwrap(), 1);
    assert!(list_exclusions(&db).unwrap().is_empty());
    assert!(watcher.exclusions().is_empty());

    scanner
        .scan(&ScanOptions {
            roots: vec![root],
            mode: ScanMode::Incremental,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(list_track_ids(&db).len(), 2);
}

#[test]
fn move_files_to_trash_handles_missing_and_existing_silent_files() {
    let dir = tempdir().unwrap();
    let missing = dir.path().join("DoesNotExist.wav");
    assert!(move_files_to_trash(std::slice::from_ref(&missing)).unwrap().is_empty());

    let silent = dir.path().join("TrashMeSilent.wav");
    write_silent_wav(&silent, 1);
    assert!(silent.exists());

    let trashed = move_files_to_trash(&[missing.clone(), silent.clone()]).unwrap();
    assert_eq!(trashed, vec![silent.clone()]);
    assert!(!silent.exists());

    // Calling again after removal gracefully skips now-missing file
    assert!(move_files_to_trash(&[silent]).unwrap().is_empty());
}

#[test]
fn scan_service_startup_syncs_sqlite_and_settings_exclusions_into_watcher() {
    let dir = tempdir().unwrap();
    let db = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
    let settings = Arc::new(
        SettingsStore::load_or_default(dir.path().join("settings.json"), dir.path().join("cache"))
            .unwrap(),
    );

    let db_excl = dir.path().join("DbExcluded");
    let settings_excl = dir.path().join("SettingsExcluded");
    add_exclusion(&db, &db_excl.to_string_lossy(), "user").unwrap();
    settings
        .update(|s| {
            s.library_exclusions = vec![
                db_excl.to_string_lossy().into_owned(),
                settings_excl.to_string_lossy().into_owned(),
            ];
        })
        .unwrap();

    let scanner = Arc::new(LibraryScanner::new(db));
    let watcher = Arc::new(LibraryWatcherService::start(Duration::from_millis(60), None).unwrap());
    let service = LibraryScanService::start(
        scanner,
        watcher.clone(),
        settings,
        dir.path().join("covers"),
    )
    .unwrap();

    let active = watcher.exclusions();
    let expected_db = normalize_portable_library_path(&db_excl.to_string_lossy());
    let expected_settings = normalize_portable_library_path(&settings_excl.to_string_lossy());
    assert_eq!(active.len(), 2);
    assert!(active.contains(&expected_db));
    assert!(active.contains(&expected_settings));

    service.shutdown();
}

#[test]
fn core_services_and_library_view_helpers_work_end_to_end() {
    let db = TwilightDb::open_in_memory().unwrap();

    // Empty-DB safety for A-Z rail counts & folders
    let empty_counts = index_letter_counts(&db).unwrap();
    assert_eq!(empty_counts.len(), 27);
    assert_eq!(empty_counts[&'A'], 0);
    assert_eq!(empty_counts[&'#'], 0);
    assert!(folder_summaries(&db).unwrap().is_empty());

    upsert_tracks(
        &db,
        &[
            TrackInput {
                id: "t-rock".into(),
                title: "Avalon".into(),
                artist: "Rock Band".into(),
                album: "Rock Vol 1".into(),
                duration: 120.0,
                file_path: "D:/Music/FolderRock/Avalon.wav".into(),
                ..Default::default()
            },
            TrackInput {
                id: "t-jazz".into(),
                title: "1984 Intro".into(),
                artist: "Jazz Trio".into(),
                album: "Jazz Vol 1".into(),
                duration: 90.0,
                file_path: "D:/Music/FolderJazz/1984.wav".into(),
                ..Default::default()
            },
            TrackInput {
                id: "t-cjk".into(),
                title: "星河夜曲".into(),
                artist: "Composer".into(),
                album: "Nocturne".into(),
                duration: 150.0,
                file_path: "D:/Music/FolderJazz/Star.wav".into(),
                ..Default::default()
            },
        ],
    )
    .unwrap();

    // LibraryView helpers: A-Z/# counts & real folder summaries
    let counts = index_letter_counts(&db).unwrap();
    assert_eq!(counts.len(), 27);
    assert_eq!(counts[&'A'], 1);
    assert_eq!(counts[&'#'], 1);
    assert_eq!(counts[&'X'], 1); // 星 -> X

    let folders = folder_summaries(&db).unwrap();
    assert_eq!(folders.len(), 2);
    let folder_names: Vec<&str> = folders.iter().map(|f| f.name.as_str()).collect();
    assert!(folder_names.contains(&"FolderRock"));
    assert!(folder_names.contains(&"FolderJazz"));
    let jazz_folder = folders.iter().find(|f| f.name == "FolderJazz").unwrap();
    assert_eq!(jazz_folder.track_count, 2);

    // TagsService CRUD + color + merge + bulk track assign
    let tags = TagsService::new(db.clone());
    let tag_a = tags.create_tag("Favorites Mix", Some("#ef4444")).unwrap();
    let tag_b = tags.create_tag("Night", Some("#3b82f6")).unwrap();
    assert_eq!(tags.list_all_tags().unwrap().len(), 2);
    let tag_a = tags.set_tag_color(&tag_a.id, Some("#22c55e")).unwrap();
    assert_eq!(tag_a.color.as_deref(), Some("#22c55e"));

    tags.assign_tracks(&tag_a.id, &["t-rock".into()], true)
        .unwrap();
    tags.assign_tracks(&tag_b.id, &["t-jazz".into()], true)
        .unwrap();
    let merged = tags.merge_tags(&tag_b.id, &tag_a.id).unwrap();
    assert_eq!(merged.member_count, 2);
    assert_eq!(
        tags.list_track_ids_for_tag(&tag_a.id).unwrap(),
        vec!["t-rock", "t-jazz"]
    );
    assert_eq!(tags.list_tags_for_track("t-jazz").unwrap().len(), 1);
    let map = tags
        .list_track_tag_ids_map(&["t-rock".into(), "t-jazz".into(), "t-cjk".into()])
        .unwrap();
    assert_eq!(map.len(), 2);
    assert!(tags.delete_tag(&tag_a.id).unwrap());

    // RatingsService local rating + browse
    let ratings = RatingsService::new(db.clone());
    ratings
        .set_local_track_rating("t-rock", None, Some(9), 100)
        .unwrap();
    ratings
        .set_local_track_rating("t-jazz", None, Some(5), 200)
        .unwrap();
    assert_eq!(
        ratings
            .local_track_detail("t-rock")
            .unwrap()
            .value
            .unwrap()
            .steps,
        Some(9)
    );
    let (total_rated, rated) = ratings
        .list_rated_items(Some(6), None, "rating_desc", 0, 10)
        .unwrap();
    assert_eq!(total_rated, 1);
    assert_eq!(rated[0].track_id.as_deref(), Some("t-rock"));

    // PreferencesService track favorite/ban mutual exclusivity + browse
    let prefs = PreferencesService::new(db);
    prefs
        .set_track_preference("t-rock", PreferenceState::Favorite, 100)
        .unwrap();
    prefs
        .set_track_preference("t-jazz", PreferenceState::Ban, 200)
        .unwrap();
    assert_eq!(
        prefs.get_track_preference("t-rock").unwrap(),
        PreferenceState::Favorite
    );
    assert_eq!(
        prefs.get_track_preference("t-jazz").unwrap(),
        PreferenceState::Ban
    );
    let (pref_total, pref_items) = prefs
        .list_preference_items(None, Some("track"), 0, 10)
        .unwrap();
    assert_eq!(pref_total, 2);
    assert_eq!(pref_items[0].track_id.as_deref(), Some("t-jazz"));
    assert_eq!(pref_items[1].track_id.as_deref(), Some("t-rock"));
}

#[test]
fn watcher_preserves_settings_exclusions_across_db_exclusion_mutations() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("Music");
    let wav_a = root.join("Alpha.wav");
    let wav_b = root.join("Beta.wav");
    let settings_dir = root.join("SettingsIgnored");
    let wav_settings = settings_dir.join("Hidden.wav");
    let other_settings_dir = root.join("OtherSettingsIgnored");
    write_silent_wav(&wav_a, 1);
    write_silent_wav(&wav_b, 1);
    write_silent_wav(&wav_settings, 1);

    let db = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let watcher = LibraryWatcherService::start(Duration::from_millis(60), None).unwrap();
    watcher.apply_roots(std::slice::from_ref(&root)).unwrap();

    // Simulate frozen `app_core.rs` applying `settings.library_exclusions`
    watcher.set_exclusions(vec![settings_dir.to_string_lossy().into_owned()]);
    let expected_settings = normalize_portable_library_path(&settings_dir.to_string_lossy());
    assert_eq!(watcher.exclusions(), vec![expected_settings.clone()]);

    scanner
        .scan(&ScanOptions {
            roots: vec![root.clone()],
            mode: ScanMode::Incremental,
            ..Default::default()
        })
        .unwrap();
    let ids = list_track_ids(&db);
    let alpha_id = db
        .read(|c| {
            c.query_row(
                "SELECT id FROM tracks WHERE file_name = 'Alpha.wav'",
                [],
                |r| r.get::<_, String>(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    assert!(ids.contains(&alpha_id));

    // 1. remove_tracks_with_exclusion calls sync_exclusions_from_db(db, &[]) -> MUST retain settings exclusion!
    let removed = remove_tracks_with_exclusion(
        &db,
        Some(&watcher),
        std::slice::from_ref(&alpha_id),
        true,
        "user",
    )
    .unwrap();
    assert_eq!(removed.removed_count, 1);
    let expected_alpha = normalize_portable_library_path(&wav_a.to_string_lossy());
    let active_after_remove = watcher.exclusions();
    assert!(active_after_remove.contains(&expected_alpha));
    assert!(active_after_remove.contains(&expected_settings));

    // Synthetic watcher event under settings_dir MUST still be suppressed
    watcher.push_synthetic_event(Event {
        kind: EventKind::Create(CreateKind::File),
        paths: vec![wav_settings.clone()],
        attrs: Default::default(),
    });
    std::thread::sleep(Duration::from_millis(180));
    assert!(watcher.drain_settled_changes().is_empty());

    // 2. restore_exclusion removes alpha from DB -> MUST still retain settings exclusion!
    assert!(restore_exclusion(&db, Some(&watcher), &wav_a.to_string_lossy()).unwrap());
    let active_after_restore = watcher.exclusions();
    assert!(!active_after_restore.contains(&expected_alpha));
    assert_eq!(active_after_restore, vec![expected_settings.clone()]);

    // 3. Re-add DB exclusion then clear_all_exclusions -> MUST still retain settings exclusion!
    add_exclusion(&db, &wav_b.to_string_lossy(), "user").unwrap();
    sync_watcher_exclusions(&db, &watcher, &[]).unwrap();
    let expected_beta = normalize_portable_library_path(&wav_b.to_string_lossy());
    assert!(watcher.exclusions().contains(&expected_beta));
    assert!(watcher.exclusions().contains(&expected_settings));

    assert_eq!(clear_all_exclusions(&db, Some(&watcher)).unwrap(), 1);
    assert_eq!(watcher.exclusions(), vec![expected_settings.clone()]);

    // 4. Reverse direction: updating settings exclusions via set_exclusions MUST preserve DB exclusions!
    add_exclusion(&db, &wav_b.to_string_lossy(), "user").unwrap();
    sync_watcher_exclusions(&db, &watcher, &[]).unwrap();
    watcher.set_exclusions(vec![other_settings_dir.to_string_lossy().into_owned()]);
    let expected_other = normalize_portable_library_path(&other_settings_dir.to_string_lossy());
    let active_after_settings_update = watcher.exclusions();
    assert!(active_after_settings_update.contains(&expected_beta));
    assert!(active_after_settings_update.contains(&expected_other));
    assert!(!active_after_settings_update.contains(&expected_settings));

    // Clearing settings exclusions removes extra paths while preserving DB exclusions
    watcher.set_exclusions(Vec::new());
    assert_eq!(watcher.exclusions(), vec![expected_beta]);
}
