use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tempfile::TempDir;
use twilight_core::scanner::{ScanObserver, ScanPhase, ScanProgress};
use twilight_core::{
    AppCore, AppCorePaths, LibraryScanner, ScanJobState, ScanMode, ScanOptions, SettingsStore,
};
use twilight_db::TwilightDb;

fn wav(path: &Path) {
    let mut data = Vec::new();
    data.extend(b"RIFF");
    data.extend(236u32.to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16u32.to_le_bytes());
    data.extend(1u16.to_le_bytes());
    data.extend(1u16.to_le_bytes());
    data.extend(8000u32.to_le_bytes());
    data.extend(16000u32.to_le_bytes());
    data.extend(2u16.to_le_bytes());
    data.extend(16u16.to_le_bytes());
    data.extend(b"data");
    data.extend(200u32.to_le_bytes());
    data.extend([0u8; 200]);
    fs::write(path, data).unwrap();
}

fn track_count(db: &TwilightDb) -> i64 {
    db.read(|conn| Ok(conn.query_row("SELECT count(*) FROM tracks", [], |r| r.get(0))?))
        .unwrap()
}

fn wait_for(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !predicate() {
        assert!(Instant::now() < deadline, "condition did not settle");
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct CancelBeforeWrite {
    cancel: AtomicBool,
    snapshots: Mutex<Vec<ScanProgress>>,
}
impl ScanObserver for CancelBeforeWrite {
    fn checkpoint(&self) -> bool {
        !self.cancel.load(Ordering::SeqCst)
    }
    fn progress(&self, value: ScanProgress) {
        if value.phase == ScanPhase::Parsing && value.checked_files > 0 {
            self.cancel.store(true, Ordering::SeqCst);
        }
        self.snapshots.lock().unwrap().push(value);
    }
}

#[test]
fn cancelled_scan_does_not_write_fingerprints_or_prune_old_tracks_and_retry_is_complete() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    wav(&music.join("old.wav"));
    let db = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let options = ScanOptions {
        roots: vec![music.clone()],
        mode: ScanMode::Full,
        ..Default::default()
    };
    scanner.scan(&options).unwrap();
    fs::remove_file(music.join("old.wav")).unwrap();
    for index in 0..603 {
        wav(&music.join(format!("song-{index}.wav")));
    }
    let control = CancelBeforeWrite {
        cancel: AtomicBool::new(false),
        snapshots: Mutex::new(Vec::new()),
    };
    let cancelled = scanner.scan_observed(&options, &control).unwrap();
    assert!(cancelled.cancelled);
    assert_eq!(track_count(&db), 1);
    assert!(
        control
            .snapshots
            .lock()
            .unwrap()
            .iter()
            .all(|s| s.persisted_tracks == 0)
    );
    let physical: i64 = db
        .read(|conn| Ok(conn.query_row("SELECT count(*) FROM physical_files", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(physical, 1);
    let retry = scanner
        .scan(&ScanOptions {
            mode: ScanMode::Incremental,
            ..options
        })
        .unwrap();
    assert_eq!(retry.tracks_upserted, 603);
    assert_eq!(retry.tracks_removed, 1);
    assert_eq!(track_count(&db), 603);
    drop(scanner);
    drop(db);
    assert_eq!(
        track_count(&TwilightDb::open(dir.path().join("library.sqlite")).unwrap()),
        603
    );
}

#[test]
fn scanner_transaction_failure_can_retry_and_preserves_personal_preferences() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    wav(&music.join("song.wav"));
    let db = TwilightDb::open(dir.path().join("library.sqlite")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let options = ScanOptions {
        roots: vec![music.clone()],
        ..Default::default()
    };
    db.write(|tx| { tx.execute_batch("CREATE TRIGGER reject_scan BEFORE INSERT ON tracks BEGIN SELECT RAISE(FAIL, 'test write failure'); END;")?; Ok(()) }).unwrap();
    assert!(scanner.scan(&options).is_err());
    let physical: i64 = db
        .read(|conn| Ok(conn.query_row("SELECT count(*) FROM physical_files", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(
        physical, 0,
        "fingerprints must roll back with the failed track batch"
    );
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER reject_scan;")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(scanner.scan(&options).unwrap().tracks_upserted, 1);
    db.write(|tx| {
        tx.execute("UPDATE tracks SET is_favorite = 1, rating_steps = 7", [])?;
        Ok(())
    })
    .unwrap();
    scanner
        .scan(&ScanOptions {
            mode: ScanMode::Full,
            ..options
        })
        .unwrap();
    let personal: (bool, Option<i64>) = db
        .read(|conn| {
            Ok(
                conn.query_row("SELECT is_favorite, rating_steps FROM tracks", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?,
            )
        })
        .unwrap();
    assert_eq!(personal, (true, Some(7)));
    fs::rename(&music, dir.path().join("disconnected")).unwrap();
    assert!(
        scanner
            .scan(&ScanOptions {
                roots: vec![music],
                ..Default::default()
            })
            .is_err()
    );
    assert_eq!(track_count(&db), 1);
}

#[test]
fn application_jobs_pause_resume_cancel_reject_stale_commands_and_publish_real_counters() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    for index in 0..800 {
        wav(&music.join(format!("song-{index}.wav")));
    }
    fs::write(music.join("broken.flac"), b"not a flac").unwrap();
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(dir.path().join("profile")),
        None,
        false,
    )
    .unwrap();
    core.update_settings(|s| {
        s.watch_library = false;
        s.library_folders = vec![music.to_string_lossy().into_owned()];
    })
    .unwrap();
    let service = core.scan_service();
    let mut updates = service.subscribe();
    let job = service.scan_configured(ScanMode::Full).unwrap();
    service.pause(job).unwrap();
    wait_for(|| service.snapshot().state == ScanJobState::Paused);
    let paused = service.snapshot();
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(service.snapshot(), paused);
    assert!(service.scan_configured(ScanMode::Full).is_err());
    assert!(service.resume(job + 1).is_err());
    service.cancel(job).unwrap();
    wait_for(|| service.snapshot().state == ScanJobState::Cancelled);
    assert_eq!(track_count(core.db()), 0);
    let job2 = service.scan_configured(ScanMode::Full).unwrap();
    service.pause(job2).unwrap();
    wait_for(|| service.snapshot().state == ScanJobState::Paused);
    service.resume(job2).unwrap();
    wait_for(|| service.snapshot().state == ScanJobState::Completed);
    assert!(updates.has_changed().unwrap());
    let completed = updates.borrow_and_update().clone();
    assert_eq!(completed.progress.checked_files, 801);
    assert_eq!(completed.progress.parsed_files, 801);
    assert_eq!(completed.progress.persisted_tracks, 800);
    assert_eq!(completed.progress.failed_files, 1);
    assert!(completed.error.is_some());
    assert_eq!(track_count(core.db()), 800);
    assert!(service.cancel(job).is_err());
}

#[test]
fn watcher_updates_database_without_a_window_and_settings_survive_restart() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    let profile = dir.path().join("profile");
    let core = AppCore::bootstrap(AppCorePaths::isolated(&profile), None, false).unwrap();
    core.update_settings(|s| {
        s.watch_library = true;
        s.library_folders = vec![music.to_string_lossy().into_owned()];
    })
    .unwrap();
    wav(&music.join("new.wav"));
    wait_for(|| track_count(core.db()) == 1);
    wait_for(|| core.scan_service().snapshot().state == ScanJobState::Completed);
    assert!(core.scan_service().snapshot().from_watcher);
    assert!(core.watcher().status()[0].last_event_at_ms.is_some());
    assert!(core.watcher().status()[0].last_reconcile_at_ms.is_some());
    fs::remove_file(music.join("new.wav")).unwrap();
    wait_for(|| track_count(core.db()) == 0);
    drop(core);
    let reopened = AppCore::bootstrap(AppCorePaths::isolated(&profile), None, false).unwrap();
    assert_eq!(
        reopened.settings().snapshot().library_folders,
        vec![twilight_db::identity::normalize_portable_library_path(
            &music.to_string_lossy()
        )]
    );
    assert!(reopened.watcher().status()[0].active);
}

#[test]
fn watcher_edits_one_file_in_a_populated_library() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    for album in 0..16 {
        let folder = music.join(format!("album-{album}"));
        fs::create_dir_all(&folder).unwrap();
        for song in 0..64 {
            wav(&folder.join(format!("song-{song}.wav")));
        }
    }
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(dir.path().join("profile")),
        None,
        false,
    )
    .unwrap();
    let path = music.join("album-0/song-0.wav");
    twilight_db::library::upsert_physical_files(
        core.db(),
        &[twilight_db::library::PhysicalFileInput {
            file_key: "migrated-file".into(),
            abs_path: path.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
    twilight_db::library::upsert_tracks(
        core.db(),
        &[twilight_db::library::TrackInput {
            id: "migrated-track".into(),
            file_key: "migrated-file".into(),
            file_path: path.to_string_lossy().into_owned(),
            source: "local".into(),
            is_favorite: true,
            ..Default::default()
        }],
    )
    .unwrap();
    core.scan_service().import_roots(vec![music.clone()]).unwrap();
    wait_for(|| core.scan_service().snapshot().state == ScanJobState::Completed);
    assert_eq!(track_count(core.db()), 1024);
    core.update_settings(|s| s.watch_library = true).unwrap();
    core.watcher().discard_pending_changes();
    let portable = twilight_db::identity::normalize_portable_library_path(&path.to_string_lossy());
    let row = || {
        core.db()
            .read(|conn| {
                Ok(conn.query_row(
                    "SELECT t.id, f.size, t.is_favorite FROM tracks t JOIN physical_files f USING(file_key)
                     WHERE t.portable_path=?1 COLLATE NOCASE AND t.source='local'",
                    [&portable],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, bool>(2)?)),
                )?)
            })
            .unwrap()
    };
    let (old_id, old_size, favorite) = row();
    assert_eq!(old_id, "migrated-track");
    assert!(favorite);
    let mut data = fs::read(&path).unwrap();
    data[4..8].copy_from_slice(&436u32.to_le_bytes());
    data[40..44].copy_from_slice(&400u32.to_le_bytes());
    data.extend([0; 200]);
    let old_job = core.scan_service().snapshot().job_id;
    let started = Instant::now();
    fs::write(&path, data).unwrap();
    wait_for(|| {
        let job = core.scan_service().snapshot();
        job.job_id > old_job && job.state == ScanJobState::Completed
    });
    let job = core.scan_service().snapshot();
    assert!(job.from_watcher);
    assert_eq!(row(), (old_id, old_size + 200, true));
    assert_eq!(track_count(core.db()), 1024);
    eprintln!("single edit in 1024 files: {:?}, {:?}", started.elapsed(), job.progress);
    assert_eq!(job.progress.total_files, 1);
    assert_eq!(job.progress.checked_files, 1);
    assert_eq!(job.progress.metadata_attempts, 1);
    assert_eq!(job.progress.persisted_tracks, 1);

    fs::remove_file(&path).unwrap();
    wait_for(|| {
        let next = core.scan_service().snapshot();
        next.job_id > job.job_id && next.state == ScanJobState::Completed
    });
    let removed = core.scan_service().snapshot();
    assert_eq!(removed.removed_tracks, 1);
    assert_eq!(removed.progress.checked_files, 0);
    assert_eq!(track_count(core.db()), 1023);
}

#[test]
fn watcher_reconciles_a_sidecar_with_a_different_basename() {
    use rusqlite::OptionalExtension;

    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    wav(&music.join("backing.wav"));
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(dir.path().join("profile")),
        None,
        false,
    )
    .unwrap();
    let cue_title = || {
        core.db()
            .read(|conn| {
                Ok(conn
                    .query_row("SELECT title FROM tracks WHERE cue_track_no=1", [], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()?)
            })
            .unwrap()
    };
    core.scan_service().import_roots(vec![music.clone()]).unwrap();
    wait_for(|| core.scan_service().snapshot().state == ScanJobState::Completed);
    core.update_settings(|s| s.watch_library = true).unwrap();

    let cue = music.join("edition.cue");
    fs::write(&cue, "FILE \"backing.wav\" WAVE\n TRACK 01 AUDIO\n TITLE \"Edition\"\n INDEX 01 00:00:00\n").unwrap();
    wait_for(|| cue_title().as_deref() == Some("Edition"));
    fs::remove_file(&cue).unwrap();
    wait_for(|| cue_title().is_none() && track_count(core.db()) == 1);
}

#[test]
fn failed_settings_write_keeps_the_last_persisted_value() {
    let dir = TempDir::new().unwrap();
    let parent = dir.path().join("data");
    fs::create_dir(&parent).unwrap();
    let settings =
        SettingsStore::new_default(parent.join("settings.json"), dir.path().join("cache"));
    settings.update(|s| s.watch_library = false).unwrap();
    fs::rename(&parent, dir.path().join("previous")).unwrap();
    fs::write(&parent, b"parent is no longer a directory").unwrap();
    assert!(settings.update(|s| s.watch_library = true).is_err());
    assert!(!settings.snapshot().watch_library);
}

#[test]
fn reset_drains_paused_work_invalidates_old_journal_and_explicit_rescan_recovers() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    for index in 0..603 {
        wav(&music.join(format!("song-{index}.wav")));
    }
    let profile = dir.path().join("profile");
    let core = AppCore::bootstrap(AppCorePaths::isolated(&profile), None, false).unwrap();
    core.update_settings(|s| {
        s.watch_library = false;
        s.library_folders = vec![music.to_string_lossy().into_owned()];
        s.genre_separators = "||+\n".into();
    })
    .unwrap();
    core.scan_configured_folders(ScanMode::Full).unwrap();
    let revision = twilight_db::library::get_browse_revision(core.db(), "library").unwrap();
    let job = core.scan_service().scan_configured(ScanMode::Full).unwrap();
    core.scan_service().pause(job).unwrap();
    wait_for(|| core.scan_service().snapshot().state == ScanJobState::Paused);
    let old_journal = fs::read(profile.join("data/library-scan.json")).unwrap();
    assert!(core.scan_service().reset_library(revision - 1).is_err());
    assert_eq!(track_count(core.db()), 603);
    assert_eq!(
        core.scan_service().snapshot().state,
        ScanJobState::Interrupted
    );
    let result = core.scan_service().reset_library(revision).unwrap();
    assert_eq!(result.removed_tracks, 603);
    assert_eq!(track_count(core.db()), 0);
    assert_eq!(
        core.scan_service().snapshot().state,
        ScanJobState::Cancelled
    );
    assert!(core.scan_service().resume(job).is_err());
    assert_eq!(fs::read_dir(&music).unwrap().count(), 603);
    core.shutdown().unwrap();
    drop(core);
    // Simulate a crash after the DB commit but before writing the JSON journal.
    fs::write(profile.join("data/library-scan.json"), old_journal).unwrap();
    let restarted = AppCore::bootstrap(AppCorePaths::isolated(&profile), None, false).unwrap();
    assert_eq!(track_count(restarted.db()), 0);
    assert_eq!(
        restarted.scan_service().snapshot().state,
        ScanJobState::Cancelled
    );
    assert!(restarted.scan_service().resume(job).is_err());
    assert_eq!(restarted.settings().snapshot().genre_separators, "|+");
    restarted
        .scan_service()
        .scan_configured(ScanMode::Full)
        .unwrap();
    wait_for(|| restarted.scan_service().snapshot().state == ScanJobState::Completed);
    assert_eq!(track_count(restarted.db()), 603);
}

#[test]
fn shutdown_preserves_an_interrupted_job_that_resumes_after_restart() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    for index in 0..600 {
        wav(&music.join(format!("song-{index}.wav")));
    }
    let profile = dir.path().join("profile");
    let core = AppCore::bootstrap(AppCorePaths::isolated(&profile), None, false).unwrap();
    core.update_settings(|s| {
        s.watch_library = false;
        s.library_folders = vec![music.to_string_lossy().into_owned()];
        s.music_identification.history = true;
        s.music_identification.new_imports = false;
        s.music_identification.sources.clear();
        s.music_identification.ncm_local_fallback = Some(false);
        s.music_identification.language = Some("zh-Hant".into());
    })
    .unwrap();
    let job = core.scan_service().scan_configured(ScanMode::Full).unwrap();
    core.scan_service().pause(job).unwrap();
    wait_for(|| core.scan_service().snapshot().state == ScanJobState::Paused);
    core.shutdown().unwrap();
    assert_eq!(
        core.scan_service().snapshot().state,
        ScanJobState::Interrupted
    );
    assert!(core.scan_service().scan_configured(ScanMode::Full).is_err());
    drop(core);
    let resumed = AppCore::bootstrap(AppCorePaths::isolated(&profile), None, false).unwrap();
    assert_eq!(
        resumed.scan_service().snapshot().state,
        ScanJobState::Interrupted
    );
    assert_eq!(resumed.scan_service().snapshot().job_id, job);
    let preferences = resumed.settings().snapshot().music_identification;
    assert!(preferences.history);
    assert!(!preferences.new_imports);
    assert!(preferences.sources.is_empty());
    assert_eq!(preferences.ncm_local_fallback, Some(false));
    assert_eq!(preferences.language.as_deref(), Some("zh-Hant"));
    resumed.scan_service().resume(job).unwrap();
    wait_for(|| resumed.scan_service().snapshot().state == ScanJobState::Completed);
    assert_eq!(track_count(resumed.db()), 600);
}

#[test]
fn unavailable_watcher_root_is_polled_and_recovers_when_the_folder_returns() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("temporarily-offline");
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(dir.path().join("profile")),
        None,
        false,
    )
    .unwrap();
    core.update_settings(|s| {
        s.watch_library = true;
        s.library_folders = vec![music.to_string_lossy().into_owned()];
    })
    .unwrap();
    let unavailable = core.watcher().status();
    assert!(!unavailable[0].active);
    assert!(unavailable[0].last_error.is_some());
    fs::create_dir(&music).unwrap();
    wav(&music.join("reconnected.wav"));
    wait_for(|| track_count(core.db()) == 1);
    wait_for(|| core.watcher().status()[0].active);
    assert!(core.scan_service().snapshot().from_watcher);
}

#[test]
fn corrupt_scan_journal_reports_recovery_error_without_blocking_existing_library() {
    let dir = TempDir::new().unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    wav(&music.join("song.wav"));
    let paths = AppCorePaths::isolated(dir.path().join("profile"));
    let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
    core.update_settings(|s| {
        s.watch_library = false;
        s.library_folders = vec![music.to_string_lossy().into_owned()];
    })
    .unwrap();
    core.scan_configured_folders(ScanMode::Full).unwrap();
    drop(core);
    fs::write(paths.data_dir.join("library-scan.json"), b"corrupt").unwrap();
    let reopened = AppCore::bootstrap(paths, None, false).unwrap();
    assert_eq!(track_count(reopened.db()), 1);
    assert_eq!(
        reopened.scan_service().snapshot().state,
        ScanJobState::Failed
    );
    assert!(
        reopened
            .scan_service()
            .snapshot()
            .error
            .unwrap()
            .contains("无法恢复上次扫描")
    );
    reopened
        .scan_service()
        .scan_configured(ScanMode::Full)
        .unwrap();
    wait_for(|| reopened.scan_service().snapshot().state == ScanJobState::Completed);
    assert_eq!(track_count(reopened.db()), 1);
}

#[test]
fn file_maintenance_preserves_a_user_paused_scan_and_does_not_start_a_second_job() {
    let dir = TempDir::new().unwrap();
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(dir.path().join("profile")),
        None,
        false,
    )
    .unwrap();
    let music = dir.path().join("music");
    fs::create_dir(&music).unwrap();
    for i in 0..48 {
        wav(&music.join(format!("{i}.wav")));
    }
    let jobs = core.scan_service();
    let id = jobs.scan_roots(vec![music], ScanMode::Full).unwrap();
    jobs.pause(id).unwrap();
    wait_for(|| jobs.snapshot().state == ScanJobState::Paused);
    let (answer, warning) = jobs.maintain_files(|| 7).unwrap();
    assert_eq!(answer, 7);
    assert!(warning.is_none());
    wait_for(|| jobs.snapshot().state == ScanJobState::Paused);
    assert_eq!(jobs.snapshot().job_id, id);
    jobs.resume(id).unwrap();
    wait_for(|| jobs.snapshot().state == ScanJobState::Completed);
    assert_eq!(track_count(core.db()), 48);
    core.shutdown().unwrap();
}
