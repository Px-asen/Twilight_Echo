use std::{fs, path::Path, sync::Arc};
use twilight_core::{
    AppCore, AppCorePaths,
    file_tags::{self, Patch},
};
use twilight_db::{
    file_tags as selection,
    library::{self, TrackInput},
};
use twilight_media::tags::read_audio_metadata;
fn wav(path: &Path) {
    let mut bytes = vec![];
    let length = 16000_u32;
    bytes.extend(b"RIFF");
    bytes.extend((36 + length).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(8000_u32.to_le_bytes());
    bytes.extend(16000_u32.to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(length.to_le_bytes());
    bytes.resize(44 + length as usize, 0);
    fs::write(path, bytes).unwrap();
}
fn app(root: &Path) -> Arc<AppCore> {
    let app =
        AppCore::bootstrap(AppCorePaths::isolated(root.join("profile")), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.library_folders = vec![root.join("music").to_string_lossy().into_owned()];
    })
    .unwrap();
    app
}
fn select(app: &AppCore, path: &Path) -> selection::Selection {
    let raw = path.to_string_lossy();
    let key = twilight_db::identity::compute_stable_hex_id(
        "file:",
        &twilight_db::identity::normalize_portable_library_path(&raw),
    );
    library::upsert_physical_files(
        app.db(),
        &[library::PhysicalFileInput {
            file_key: key.clone(),
            abs_path: raw.to_string(),
            size: fs::metadata(path).unwrap().len() as i64,
            ..Default::default()
        }],
    )
    .unwrap();
    let revision = library::upsert_tracks(
        app.db(),
        &[TrackInput {
            id: "chosen".into(),
            file_key: key,
            source: "local".into(),
            title: "Before".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            file_path: path.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
    selection::capture(app.db(), &["chosen".into()], revision).unwrap()
}
#[test]
fn preview_write_uses_real_file_backup_and_restore_requires_current_authorization() {
    let temp = tempfile::tempdir().unwrap();
    let music = temp.path().join("music");
    fs::create_dir(&music).unwrap();
    let path = music.join("one.wav");
    wav(&path);
    let original = fs::read(&path).unwrap();
    let app = app(temp.path());
    let selected = select(&app, &path);
    assert_eq!(
        fs::read(&path).unwrap(),
        original,
        "capturing a preview does not write files"
    );
    let receipt = file_tags::write(
        app.clone(),
        selected,
        Patch {
            title: "Written title".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(receipt.rows.len(), 1);
    assert_eq!(receipt.rows[0].status, "success");
    assert_eq!(receipt.rows[0].id.as_deref(), Some("chosen"));
    assert_eq!(
        app.db()
            .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get::<_, i64>(0))?))
            .unwrap(),
        1,
        "rescanning a verbatim I/O path must not create a second track"
    );
    assert_eq!(
        library::get_track_by_id(app.db(), "chosen")
            .unwrap()
            .unwrap()
            .title,
        "Written title"
    );
    assert_eq!(
        read_audio_metadata(&path, false).unwrap().title,
        "Written title"
    );
    app.update_settings(|s| s.library_folders.clear()).unwrap();
    assert!(file_tags::restore(app.clone()).is_err());
    assert_eq!(
        read_audio_metadata(&path, false).unwrap().title,
        "Written title"
    );
    app.update_settings(|s| s.library_folders = vec![music.to_string_lossy().into_owned()])
        .unwrap();
    let restored = file_tags::restore(app.clone()).unwrap();
    assert_eq!(restored.rows[0].status, "success");
    assert_eq!(fs::read(&path).unwrap(), original);
    app.shutdown().unwrap();
}
#[test]
fn invalid_audio_and_outside_files_do_not_fall_back_to_metadata_updates() {
    let temp = tempfile::tempdir().unwrap();
    let music = temp.path().join("music");
    fs::create_dir(&music).unwrap();
    let invalid = music.join("invalid.wav");
    fs::write(&invalid, b"invalid wave").unwrap();
    let app = app(temp.path());
    let selected = select(&app, &invalid);
    let result = file_tags::write(
        app.clone(),
        selected,
        Patch {
            title: "Must not appear".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        result.rows[0].status, "rolledBack",
        "the invalid source is copied back from its backup after the tag parser rejects it"
    );
    assert_eq!(fs::read(&invalid).unwrap(), b"invalid wave");
    assert_eq!(
        library::get_track_by_id(app.db(), "chosen")
            .unwrap()
            .unwrap()
            .title,
        "Before"
    );
    let outside = temp.path().join("outside.wav");
    wav(&outside);
    let selected = select(&app, &outside);
    let before = fs::read(&outside).unwrap();
    assert!(
        file_tags::write(
            app.clone(),
            selected,
            Patch {
                title: "Blocked".into(),
                ..Default::default()
            }
        )
        .is_err()
    );
    assert_eq!(fs::read(&outside).unwrap(), before);
    app.shutdown().unwrap();
}
#[test]
fn interrupted_copy_back_failure_remains_visible_to_explicit_recovery() {
    let temp = tempfile::tempdir().unwrap();
    let music = temp.path().join("music");
    fs::create_dir(&music).unwrap();
    let path = music.join("recover.wav");
    wav(&path);
    let original = fs::read(&path).unwrap();
    let app = app(temp.path());
    let selected = select(&app, &path);
    file_tags::write(
        app.clone(),
        selected,
        Patch {
            title: "New label".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let journal_path = twilight_media::tag_writer::tag_journal_path(
        &twilight_core::maintenance::tag_backup_root(&app),
    );
    let mut journal: serde_json::Value =
        serde_json::from_slice(&fs::read(&journal_path).unwrap()).unwrap();
    journal["state"] = "writing".into();
    journal["entries"][0]["status"] = "failed".into();
    journal["entries"][0]["error"] = "Rollback failed: simulated sharing violation".into();
    fs::write(&journal_path, serde_json::to_vec(&journal).unwrap()).unwrap();
    // An actual unavailable target must keep its journal and backup for the next attempt.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let backup_root = twilight_core::maintenance::tag_backup_root(&app);
    let missed = twilight_media::tag_writer::recover_interrupted_tag_writes(&backup_root)
        .unwrap()
        .unwrap();
    assert_eq!(
        missed.state,
        twilight_media::tag_writer::TagWriteJournalState::Writing
    );
    assert_eq!(
        missed.results[0].status,
        twilight_media::tag_writer::TagOperationStatus::Failed
    );
    let interrupted = twilight_media::tag_writer::read_tag_write_journal(&backup_root)
        .unwrap()
        .unwrap();
    assert!(interrupted.interrupted && interrupted.backup_available);
    fs::remove_dir(&path).unwrap();
    fs::write(&path, b"target is writable again").unwrap();
    let receipt = file_tags::restore(app.clone()).unwrap();
    assert_eq!(
        receipt.rows.len(),
        1,
        "a failed copy-back path must remain visible for retry"
    );
    assert_eq!(receipt.rows[0].status, "success");
    assert_eq!(fs::read(&path).unwrap(), original);
    app.shutdown().unwrap();
}
#[test]
fn untouched_prefill_never_writes_scanner_placeholders_into_files() {
    let before = serde_json::json!({
        "title": "Before", "artist": "Unknown Artist", "album": "Unknown Album", "genre": "Pop",
    });
    let original = Patch::from_file(&before);
    assert_eq!(original.title, "Before");
    assert_eq!(original.genre, "Pop");
    assert!(original.artist.is_empty() && original.album.is_empty());
    assert!(original.changes_from(&original).values().is_empty(), "an untouched form has nothing to write");
    let mut form = original.clone();
    form.title = "Edited".into();
    form.genre = " Pop ".into();
    let changes = form.changes_from(&original);
    assert_eq!(changes.values(), vec![("标题", "Edited".to_owned())]);
    let input = changes.tags().unwrap();
    assert!(input.album.is_keep() && input.artists.is_keep() && input.genres.is_keep());

    let temp = tempfile::tempdir().unwrap();
    let music = temp.path().join("music");
    fs::create_dir(&music).unwrap();
    let path = music.join("no-album.wav");
    wav(&path);
    let app = app(temp.path());
    let receipt = file_tags::write(app.clone(), select(&app, &path), changes).unwrap();
    assert_eq!(receipt.rows[0].status, "success");
    let meta = read_audio_metadata(&path, false).unwrap();
    assert_eq!(meta.title, "Edited");
    assert!(meta.identity_tags.album.is_none(), "the file still has no album tag");
    app.shutdown().unwrap();
}
