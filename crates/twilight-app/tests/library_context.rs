#![cfg(feature = "full")]
use twilight_app::library_context::TrackContext;
use twilight_core::twilight_db::{library::*, personal::*, queue::read_queue_page};
use twilight_core::{AppCore, AppCorePaths, PlaybackTransportState, library_view::LibraryView};

#[test]
fn context_preserves_selection_and_operates_on_all_selected_rows_with_rollback() {
    let directory = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(directory.path()), None, false).unwrap();
    let input = (0..1007)
        .map(|index| TrackInput {
            id: format!("track-{index:04}"),
            title: format!(" Track {index:04} "),
            artist: " Artist ".into(),
            album: "Album".into(),
            source: "local".into(),
            file_path: format!("D:/test/{index}.flac"),
            duration: 20.,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    upsert_tracks(core.db(), &input).unwrap();
    let view = LibraryView::open(core.db().clone(), &LibraryQuery::default()).unwrap();
    let ranges = vec![(499, 1007)];
    let batch = TrackContext::capture(&core, Some(&view), "track-0600", &ranges).unwrap();
    assert!(batch.uses_selection);
    assert_eq!(batch.tracks.len(), 508);
    assert_eq!(ranges, [(499, 1007)]);
    assert_eq!(
        batch.copy_text().lines().next(),
        Some("Track 0499 - Artist")
    );
    assert_eq!(
        batch.copy_text().lines().last(),
        Some("Track 1006 - Artist")
    );
    let single = TrackContext::capture(&core, Some(&view), "track-0001", &ranges).unwrap();
    assert!(!single.uses_selection);
    assert_eq!(single.tracks.len(), 1);
    use twilight_ui::{ContextMenuEntry as Entry, UiLocale};
    fn compare_actions(zh: &[Entry], en: &[Entry]) {
        assert_eq!(zh.len(), en.len());
        for (left, right) in zh.iter().zip(en) {
            match (left, right) {
                (Entry::Action { id, disabled, danger, .. }, Entry::Action { id: key, disabled: off, danger: warn, .. }) => {
                    assert_eq!((id, disabled, danger), (key, off, warn));
                }
                (Entry::Submenu { id, entries, .. }, Entry::Submenu { id: key, entries: items, .. }) => {
                    assert_eq!(id, key);
                    compare_actions(entries, items);
                }
                _ => panic!("unexpected track menu entry"),
            }
        }
    }
    let en = single.entries_for(UiLocale::EnUs);
    compare_actions(&single.entries(), &en);
    assert!(matches!(&en[1], Entry::Action { label, .. } if label.as_ref() == "Play Next"));
    let en_batch = batch.entries_for(UiLocale::EnUs);
    compare_actions(&batch.entries(), &en_batch);
    assert!(matches!(&en_batch[0], Entry::Action { label, .. } if label.as_ref() == "Add to Queue (508)"));
    batch.run(&core, "append").unwrap();
    let before = core.playback().snapshot();
    let queue = before.window.as_ref().unwrap().queue.id.clone();
    assert_eq!(before.clock.state, PlaybackTransportState::Playing);
    core.playback().pause().unwrap();
    core.playback().seek(3.).unwrap();
    single.run(&core, "next").unwrap();
    let after = core.playback().snapshot();
    assert_eq!(after.clock.position, 3.);
    assert_eq!(after.clock.state, PlaybackTransportState::Paused);
    let page = read_queue_page(core.db(), &queue, 0, 3).unwrap();
    assert_eq!(
        page.items
            .iter()
            .map(|item| item.track_id.as_str())
            .collect::<Vec<_>>(),
        ["track-0499", "track-0001", "track-0500"]
    );
    single.run(&core, "append").unwrap();
    assert_eq!(
        read_queue_page(core.db(), &queue, 509, 1).unwrap().items[0].track_id,
        "track-0001"
    );
    assert_eq!(core.playback().snapshot().clock.position, 3.);

    batch.run(&core, "favorite").unwrap();
    for id in ["track-0499", "track-1006"] {
        assert_eq!(
            get_preference(core.db(), &build_target_key("entity", "track", id)).unwrap(),
            PreferenceState::Favorite
        );
    }
    core.db().write(|tx|{tx.execute_batch("CREATE TRIGGER fail_context_preference BEFORE INSERT ON personal_preference_history WHEN NEW.target_key LIKE '%track-0600%' BEGIN SELECT RAISE(ABORT,'injected favorite write failure'); END;")?;Ok(())}).unwrap();
    assert!(batch.run(&core, "favorite").is_err());
    assert_eq!(
        get_preference(
            core.db(),
            &build_target_key("entity", "track", "track-0499")
        )
        .unwrap(),
        PreferenceState::Favorite
    );
    core.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER fail_context_preference")?;
            Ok(())
        })
        .unwrap();
    batch.run(&core, "favorite").unwrap();
    assert_eq!(
        get_preference(
            core.db(),
            &build_target_key("entity", "track", "track-1006")
        )
        .unwrap(),
        PreferenceState::None
    );
    upsert_tracks(core.db(), &[input[600].clone()]).unwrap();
    assert!(
        batch.run(&core, "favorite").is_err(),
        "changed identity/version must reject old menu targets"
    );
    let count = core.playback().snapshot().window.unwrap().queue.total;
    assert!(batch.run(&core, "append").is_err());
    assert_eq!(
        core.playback().snapshot().window.unwrap().queue.total,
        count
    );
    assert!(
        TrackContext::capture(&core, Some(&view), "track-0600", &ranges).is_err(),
        "stale query snapshot must reject row positions"
    );
    core.shutdown().unwrap();
}

#[test]
fn playlist_context_preserves_occurrence_selection_and_credited_artist_identity() {
    let directory = tempfile::tempdir().unwrap();
    let core = AppCore::bootstrap(AppCorePaths::isolated(directory.path()), None, false).unwrap();
    upsert_tracks(
        core.db(),
        &[TrackInput {
            id: "duet".into(),
            title: "Duet".into(),
            artist: "AC/DC & 歌手".into(),
            source: "local".into(),
            file_path: "D:/duet.flac".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    let items = (0..3)
        .map(|i| PlaylistItemInput {
            entry_id: Some(format!("occurrence-{i}")),
            track_id: "duet".into(),
            source: "local".into(),
            file_path: "D:/duet.flac".into(),
            snapshot_json: None,
            added_at: 1,
        })
        .collect::<Vec<_>>();
    upsert_playlist(
        core.db(),
        "playlist",
        "Test",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &items,
    )
    .unwrap();
    let view = twilight_core::twilight_db::playlist_view::open_playlist(
        core.db(),
        "playlist",
        &Default::default(),
    )
    .unwrap();
    let context = TrackContext::capture_playlist(&core, &view, 2, "duet", &[(1, 3)]).unwrap();
    assert!(context.uses_selection);
    assert_eq!(context.tracks.len(), 2);
    assert_eq!(
        context
            .artists
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>(),
        ["AC/DC", "歌手"]
    );
    for (id, _) in &context.artists {
        assert_eq!(
            LibraryView::open(
                core.db().clone(),
                &LibraryQuery {
                    artist_key: Some(id.clone()),
                    ..Default::default()
                }
            )
            .unwrap()
            .total(),
            1
        );
    }
    assert!(TrackContext::capture_playlist(&core, &view, 2, "wrong", &[]).is_err());
    context.run(&core, "playlist-remove").unwrap();
    assert!(
        get_playlist_items(core.db(), "playlist")
            .unwrap()
            .is_empty()
    );
    assert!(get_track_by_id(core.db(), "duet").unwrap().is_some());
    core.shutdown().unwrap();
}
