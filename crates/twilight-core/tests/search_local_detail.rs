use std::{
    fs,
    sync::{Arc, atomic::AtomicBool},
};
use twilight_core::{
    PlaybackOrderMode, TwilightRuntime, TwilightRuntimeConfig,
    twilight_db::{
        collection_search::{CollectionIndexCache, Kind},
        library::{LibrarySort, SortDirection, TrackInput, TrackPatch, patch_track, upsert_tracks},
        personal::upsert_app_kv_domain,
    },
};

#[tokio::test]
async fn canonical_local_detail_preserves_membership_order_selection_and_queue_fences() {
    let tmp = tempfile::tempdir().unwrap();
    let engine = Arc::new(twilight_core::tae::Engine::new().unwrap());
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("profile"), Some(engine));
    cfg.bundled_plugins_dir = Some(tmp.path().join("no-bundled"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
    let db = rt.app().db();
    // Two discs live in different folders. The third album shares the display name only.
    let bytes = 32_000u32;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((bytes + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(8_000u32.to_le_bytes());
    wav.extend(16_000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    wav.resize(44 + bytes as usize, 0);
    let tracks = (0..46)
        .map(|i| {
            let folder = if i == 45 {
                "other"
            } else if i % 2 == 0 {
                "disc-a"
            } else {
                "disc-b"
            };
            let path = tmp.path().join(folder).join(format!("{i}.wav"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, &wav).unwrap();
            TrackInput {
                id: format!("song-{i:02}"),
                title: format!("Song {i:02}"),
                artist: "Author".into(),
                album: "Night".into(),
                track_number: Some(46 - i),
                release_date: (i == 3).then(|| "2024-02-03".into()),
                source: "local".into(),
                duration: 2.,
                file_path: path.to_string_lossy().into_owned(),
                cover_ref: Some(
                    if i == 45 {
                        "cover://other.png"
                    } else {
                        "cover://night.png"
                    }
                    .into(),
                ),
                source_payload_json: Some(
                    if i % 2 == 0 {
                        r#"{"artists":[{"id":"a","name":"Author"},{"id":"g","name":"Guest"}]}"#
                    } else {
                        r#"{"artists":[{"id":"a","name":"Author"}]}"#
                    }
                    .into(),
                ),
                ..Default::default()
            }
        })
        .collect::<Vec<_>>();
    upsert_tracks(db, &tracks).unwrap();
    let cache = CollectionIndexCache::new(db.clone());
    let result = cache.page(Kind::Albums, "Night", 0, 30, None).unwrap();
    assert_eq!(result.total, 2);
    let shared = result.items.iter().find(|i| i.members.len() == 45).unwrap();
    let id = shared.summary["id"].as_str().unwrap();
    let (_, _, mut view) = rt
        .local_collection_view(Kind::Albums, id, Some(result.revision), "", None)
        .unwrap();
    assert_eq!(view.total(), 45);
    assert_eq!(view.rows(30..31).unwrap()[0].1.id, "song-14");
    let control = rt.app().playback();
    let cancel = AtomicBool::new(false);
    let state = control
        .play_collection_view(
            &control.snapshot(),
            &mut view,
            30,
            PlaybackOrderMode::Sequential,
            &cancel,
        )
        .unwrap();
    let window = state.window.unwrap();
    assert_eq!(window.queue.total, 45);
    assert_eq!(window.current.as_ref().unwrap().track_id, "song-14");
    assert_eq!(window.current.unwrap().position, 30);
    assert_eq!(window.next.unwrap().track_id, "song-13");
    let (_, _, mut artist) = rt
        .local_collection_view(
            Kind::Artists,
            "Guest",
            None,
            "Song 04",
            Some((LibrarySort::Title, SortDirection::Desc)),
        )
        .unwrap();
    let rows = artist.rows(0..50).unwrap();
    assert!(rows.iter().any(|(_, t)| t.id == "song-04"));
    assert!(
        rows.iter()
            .all(|(_, t)| t.id[5..].parse::<usize>().unwrap() % 2 == 0)
    );
    let (_, _, mut ordered) = rt
        .local_collection_view(
            Kind::Albums,
            id,
            None,
            "",
            Some((LibrarySort::Title, SortDirection::Asc)),
        )
        .unwrap();
    assert_eq!(ordered.rows(0..1).unwrap()[0].1.id, "song-00");
    let (_, facts, filtered) = rt
        .local_collection_view(Kind::Albums, id, None, "Song 04", None)
        .unwrap();
    assert!(filtered.total() < 45);
    assert_eq!(facts.duration_sec, 90.);
    assert_eq!(facts.formats, vec!["WAV"]);
    assert_eq!(facts.release_date.as_deref(), Some("2024-02-03"));
    upsert_app_kv_domain(db, "core:versions", 1, "{}").unwrap();
    assert!(
        control
            .play_collection_view(
                &control.snapshot(),
                &mut view,
                0,
                PlaybackOrderMode::Shuffle,
                &cancel
            )
            .unwrap_err()
            .to_string()
            .contains("版本偏好")
    );
    assert_eq!(control.snapshot().window.unwrap().queue.id, window.queue.id);
    patch_track(
        db,
        "song-14",
        &TrackPatch {
            album: Some("Moved".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        rt.local_collection_view(Kind::Albums, id, Some(result.revision), "", None)
            .is_err()
    );
    assert_eq!(
        rt.local_collection_view(Kind::Albums, id, None, "", None)
            .unwrap()
            .2
            .total(),
        44
    );
}
