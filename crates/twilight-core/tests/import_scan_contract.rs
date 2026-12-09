use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};
use twilight_core::{AppCore, AppCorePaths, ScanJobState, ScanMode};
use twilight_db::music_preferences::exclusions::{add_exclusion, list_exclusions};
fn finish(core: &AppCore) {
    let end = Instant::now() + Duration::from_secs(8);
    while core.scan_service().snapshot().state.is_active() {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(8));
    }
}
fn wav(path: &Path) {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend(68u32.to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(16000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(32u32.to_le_bytes());
    bytes.extend([0; 32]);
    fs::write(path, bytes).unwrap()
}
#[test]
fn only_selected_roots_are_registered_and_only_explicit_full_import_restores_their_files() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let selected = temp.path().join("Library_%");
    let sibling = temp.path().join("Library_% II");
    fs::create_dir(&selected).unwrap();
    fs::create_dir(&sibling).unwrap();
    let a = selected.join("Reclaimed.wav");
    let b = sibling.join("Excluded.wav");
    wav(&a);
    wav(&b);
    let core = AppCore::bootstrap(AppCorePaths::isolated(&profile), None, false).unwrap();
    core.update_settings(|s| s.watch_library = false).unwrap();
    for p in [&a, &b] {
        add_exclusion(core.db(), &p.to_string_lossy(), "removed").unwrap();
    }
    core.scan_service()
        .scan_roots(vec![selected.clone()], ScanMode::Full)
        .unwrap();
    finish(&core);
    assert_eq!(list_exclusions(core.db()).unwrap().len(), 2);
    assert!(core.settings().snapshot().library_folders.is_empty());
    let job = core
        .scan_service()
        .import_roots(vec![selected.clone()])
        .unwrap();
    assert_eq!(core.settings().snapshot().library_folders.len(), 1);
    finish(&core);
    let snap = core.scan_service().snapshot();
    assert_eq!(snap.job_id, job);
    assert_eq!(snap.state, ScanJobState::Completed);
    assert_eq!(snap.mode, ScanMode::Full);
    assert!(snap.explicit_import);
    assert_eq!(snap.progress.persisted_tracks, 1);
    assert_eq!(list_exclusions(core.db()).unwrap().len(), 1);
    assert!(
        list_exclusions(core.db()).unwrap()[0]
            .path
            .ends_with("Excluded.wav")
    );
    assert!(
        core.scan_service()
            .import_roots(vec![sibling.join("gone")])
            .is_err()
    );
    assert_eq!(core.scan_service().snapshot().job_id, job);
    drop(core);
    let reopened = AppCore::bootstrap(AppCorePaths::isolated(&profile), None, false).unwrap();
    assert_eq!(reopened.settings().snapshot().library_folders.len(), 1);
    assert_eq!(
        reopened
            .db()
            .read(|c| Ok(c.query_row("SELECT file_name FROM tracks", [], |r| r
                .get::<_, String>(0))?))
            .unwrap(),
        "Reclaimed.wav"
    );
    assert!(
        !reopened
            .settings()
            .snapshot()
            .music_identification
            .new_imports
    );
}
