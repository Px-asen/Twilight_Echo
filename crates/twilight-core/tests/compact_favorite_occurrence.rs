use twilight_core::{
    PlaybackOrderMode, TwilightRuntime, TwilightRuntimeConfig,
    twilight_db::{
        library::{TrackInput, upsert_tracks},
        queue::QueueInsertItem,
    },
};
#[tokio::test]
async fn the_same_local_recording_cannot_consume_a_previous_occurrences_favorite_click() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().to_owned(), None);
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg).unwrap();
    let f = tmp.path().join("repeat.wav");
    upsert_tracks(
        rt.app().db(),
        &[TrackInput {
            id: "same".into(),
            title: "Repeated local recording".into(),
            file_path: f.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
    let items = vec![
        QueueInsertItem {
            track_id: "same".into(),
            snapshot_json: None,
        },
        QueueInsertItem {
            track_id: "same".into(),
            snapshot_json: None,
        },
    ];
    let p = rt.app().playback();
    let a = p
        .load_tracks(
            &items,
            0,
            PlaybackOrderMode::Sequential,
            "local fixture",
            false,
        )
        .unwrap()
        .window
        .unwrap()
        .current
        .unwrap();
    assert!(
        rt.toggle_playing_favorite(a.entry_id.clone())
            .await
            .unwrap()
    );
    let b = p
        .load_tracks(
            &items,
            1,
            PlaybackOrderMode::Sequential,
            "local fixture",
            false,
        )
        .unwrap()
        .window
        .unwrap()
        .current
        .unwrap();
    assert_eq!(a.track_id, b.track_id);
    assert_ne!(a.entry_id, b.entry_id);
    assert!(rt.observe_favorite(Some(&b)).available);
    let denied = rt.toggle_playing_favorite(a.entry_id).await.unwrap_err();
    assert!(denied.to_string().contains("播放条目已变化"), "{denied}");
    assert!(rt.observe_favorite(Some(&b)).liked);
}

#[tokio::test]
async fn player_hearts_share_library_recording_preferences_and_preserve_queue_snapshots() {
    use serde_json::{Value, json};
    use std::sync::atomic::AtomicBool;
    use twilight_core::twilight_db::{library, music_search, personal, queue_playlist};

    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().to_owned(), None);
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg).unwrap();
    let db = rt.app().db();
    upsert_tracks(
        db,
        &[
            TrackInput {
                id: "file-a".into(),
                source: "local".into(),
                title: "One recording".into(),
                artist: "Artist".into(),
                duration: 100.,
                file_path: "C:/Music/a.flac".into(),
                ..Default::default()
            },
            TrackInput {
                id: "file-b".into(),
                source: "local".into(),
                title: "One recording".into(),
                artist: "Artist".into(),
                duration: 100.,
                file_path: "C:/Music/b.flac".into(),
                cue_start_sec: Some(42.),
                cue_end_sec: Some(88.),
                ..Default::default()
            },
        ],
    )
    .unwrap();
    let track = library::get_track_by_id(db, "file-a").unwrap().unwrap();
    let wire = db
        .read(|conn| music_search::track_data(conn, &track))
        .unwrap();
    let revision = library::get_browse_revision(db, "library").unwrap();
    let stamp = db.read(|conn| music_search::read_versions(conn)).unwrap().0;
    music_search::set_favorites(db, std::slice::from_ref(&wire), revision, &stamp, true, &AtomicBool::new(false))
        .unwrap();

    let entry = rt.app().playback().load_tracks(&[
        QueueInsertItem { track_id: "file-b".into(), snapshot_json: Some(json!({"customAlbumVersion":"deluxe","cueRange":{"startSeconds":42.0,"endSeconds":88.0}}).to_string()) }
    ], 0, PlaybackOrderMode::Sequential, "favorite contract", false).unwrap().window.unwrap().current.unwrap();
    assert!(
        rt.observe_favorite(Some(&entry)).liked,
        "a copy of the same recording inherits the library favorite"
    );
    assert!(rt.app().playback().current_favorite().unwrap());
    music_search::set_favorites(db, std::slice::from_ref(&wire), revision, &stamp, false, &AtomicBool::new(false)).unwrap();
    assert!(!rt.observe_favorite(Some(&entry)).liked, "an edit in the library invalidates the current heart");
    music_search::set_favorites(db, std::slice::from_ref(&wire), revision, &stamp, true, &AtomicBool::new(false)).unwrap();
    assert!(rt.observe_favorite(Some(&entry)).liked);
    assert!(
        !rt.toggle_playing_favorite(entry.entry_id.clone())
            .await
            .unwrap()
    );
    assert!(!rt.observe_favorite(Some(&entry)).liked);
    let favorites = personal::list_playlists(db)
        .unwrap()
        .into_iter()
        .find(|p| p.is_favorites_backing)
        .unwrap();
    assert!(
        personal::get_playlist_items(db, &favorites.id)
            .unwrap()
            .is_empty()
    );

    assert!(
        rt.toggle_playing_favorite(entry.entry_id.clone())
            .await
            .unwrap()
    );
    let saved = personal::get_playlist_items(db, &favorites.id).unwrap();
    let saved: Value = serde_json::from_str(saved[0].snapshot_json.as_deref().unwrap()).unwrap();
    let expected = db
        .read(|conn| queue_playlist::snapshot(conn, &entry))
        .unwrap();
    assert_eq!(saved["cueRange"], expected["cueRange"]);
    assert_eq!(saved["customAlbumVersion"], "deluxe");

    db.write(|tx| { tx.execute_batch("CREATE TRIGGER refuse_player_unfavorite BEFORE DELETE ON playlist_items BEGIN SELECT RAISE(ABORT,'fixture'); END;")?; Ok(()) }).unwrap();
    assert!(
        rt.toggle_playing_favorite(entry.entry_id.clone())
            .await
            .is_err()
    );
    assert!(
        rt.observe_favorite(Some(&entry)).liked,
        "failed write preserves the displayed heart"
    );
    assert_eq!(
        personal::get_playlist_items(db, &favorites.id)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        rt.app()
            .playback()
            .snapshot()
            .window
            .unwrap()
            .current
            .unwrap()
            .entry_id,
        entry.entry_id
    );
    rt.shutdown_async().await.unwrap();
}

#[test]
fn snapshot_only_queue_keeps_its_existing_favorite_entry_point() {
    use twilight_core::{AppCore, AppCorePaths};
    let dir = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let snapshot = serde_json::json!({"source":dir.path().join("recover.wav"),"duration":5});
    core.playback().load_tracks(&[QueueInsertItem { track_id:"recovered".into(), snapshot_json:Some(snapshot.to_string()) }], 0, PlaybackOrderMode::Sequential, "recovery", false).unwrap();
    assert!(core.playback().toggle_current_favorite().unwrap());
    assert!(core.playback().current_favorite().unwrap());
    assert!(!core.playback().toggle_current_favorite().unwrap());
    core.shutdown().unwrap();
}
