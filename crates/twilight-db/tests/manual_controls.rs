use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use twilight_db::{
    DbResult, TwilightDb,
    album_view::{AlbumSort, AlbumViewState},
    library::{SortDirection, TrackInput, upsert_tracks},
    manual_members::{Edit, Members, open_view},
    personal::{PlaylistItemInput, get_playlist_items, upsert_playlist},
    playlist_lifecycle::{PlaylistOrderIntent, reorder_playlist},
    playlist_view::{PlaylistQuery, open_playlist},
};

fn item(entry: &str, track: Value) -> PlaylistItemInput {
    PlaylistItemInput {
        entry_id: Some(entry.into()),
        track_id: track["id"].as_str().unwrap().into(),
        source: track["source"].as_str().unwrap_or("local").into(),
        file_path: track["filePath"].as_str().unwrap_or("").into(),
        snapshot_json: Some(track.to_string()),
        added_at: 1,
    }
}
fn save(db: &TwilightDb, id: &str, name: &str, rows: &[PlaylistItemInput]) -> DbResult<()> {
    upsert_playlist(db, id, name, "manual", "", None, false, None, None, rows)
}
fn fixture(db: &TwilightDb) -> DbResult<()> {
    upsert_tracks(
        db,
        &[TrackInput {
            id: "local".into(),
            title: "Current local".into(),
            artist: "Mira".into(),
            source: "local".into(),
            file_path: "D:/Music/a.flac".into(),
            codec: "flac".into(),
            sample_rate: Some(44100),
            bits_per_sample: Some(24),
            duration: 9.,
            ..Default::default()
        }],
    )?;
    let mut rows=(0..405).map(|i|item(&format!("e{i}"),json!({"id":format!("mock:{i}"),"source":"mock","title":"Same title","artist":if i%2==0{"Mira"}else{"Nils"},"format":"flac","sampleRate":48000,"bitDepth":24,"duration":1,"filePath":"","fileName":format!("Track {i}.flac"),"trackNumber":i+1}))).collect::<Vec<_>>();
    rows.push(item("local",json!({"id":"local","source":"local","title":"Stale title","format":"mp3","sampleRate":22050,"filePath":"D:/Music/a.flac","duration":2})));
    rows.push(item("cue",json!({"id":"local","source":"local","title":"Saved CUE","format":"dsf","sampleRate":2822400,"bitDepth":1,"filePath":"D:/Music/a.flac","dir":"D:/Cue","duration":3,"cueRange":{"startSeconds":1,"endSeconds":4}})));
    rows.push(item("offline",json!({"id":"missing","source":"local","title":"Offline","format":"mp3","sampleRate":32000,"bitDepth":8,"duration":4,"filePath":"D:/Offline/missing.mp3"})));
    rows.push(item("repeat",json!({"id":"mock:200","source":"mock","title":"Same title","artist":"Other occurrence","format":"flac","sampleRate":48000,"bitDepth":24,"duration":1,"filePath":""})));
    save(db, "source", "Mix", &rows)
}
#[test]
fn six_filters_use_live_metadata_saved_cue_and_provider_occurrences_across_pages() -> DbResult<()> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite");
    let db = TwilightDb::open(&path)?;
    fixture(&db)?;
    let base = AlbumViewState::playlist_default();
    let query = PlaylistQuery::default();
    let mut state = base.clone();
    state.filters.provider = Some("mock".into());
    state.filters.lossless = true;
    state.filters.sample_rate = Some(48000);
    state.filters.bit_depth = Some(24);
    let view = open_view(&db, "source", &query, &state)?;
    assert_eq!(view.entry_ids.len(), 406);
    assert_eq!(view.total_duration, 406.);
    let members = Members::capture(&db, &view, 205, &[(0, 406)])?;
    assert_eq!(members.snapshots()?.len(), 406);
    assert_eq!(members.snapshots()?[405]["artist"], "Other occurrence");
    state.save_playlist(&db, "Mix")?;
    drop(db);
    let db = TwilightDb::open(&path)?;
    assert_eq!(AlbumViewState::read_playlist(&db, "Mix")?, state);
    assert_eq!(AlbumViewState::read_playlist(&db, "Other")?, base);
    let mut state = base.clone();
    state.filters.dsd = true;
    let v = open_view(&db, "source", &query, &state)?;
    assert_eq!(v.entry_ids.as_ref(), ["cue"]);
    assert_eq!(v.total_duration, 3.);
    state = base.clone();
    state.filters.folder = Some("d:\\cue\\".into());
    assert_eq!(
        open_view(&db, "source", &query, &state)?.entry_ids.as_ref(),
        ["cue"]
    );
    state = base.clone();
    state.filters.sample_rate = Some(44100);
    state.filters.bit_depth = Some(24);
    state.filters.provider = Some("local".into());
    assert_eq!(
        open_view(&db, "source", &query, &state)?.entry_ids.as_ref(),
        ["local"]
    );
    state = base.clone();
    state.filters.folder = Some("D:/Offline".into());
    assert!(
        open_view(&db, "source", &query, &state)?
            .entry_ids
            .is_empty()
    );
    assert!(
        get_playlist_items(&db, "source")?
            .iter()
            .any(|p| p.entry_id == "offline")
    );
    state.filters.lossless = true;
    assert!(
        open_view(&db, "source", &query, &state)?
            .entry_ids
            .is_empty()
    );
    state = base.clone();
    state.sort_direction = SortDirection::Desc;
    assert_eq!(
        open_view(&db, "source", &query, &state)?.entry_ids,
        open_view(&db, "source", &query, &base)?.entry_ids
    );
    Ok(())
}
#[test]
fn sorting_is_stable_natural_and_missing_track_numbers_sort_last() -> DbResult<()> {
    let db = TwilightDb::open_in_memory()?;
    let rows = [
        ("ten", "Track 10.flac", Some(1)),
        ("two", "Track 2.flac", Some(1)),
        ("none", "Track 1.flac", None),
        ("tie", "Track 2.flac", Some(1)),
    ]
    .map(|(id, file, n)| {
        item(
            id,
            json!({"id":id,"source":"mock","title":"Same","fileName":file,"trackNumber":n}),
        )
    });
    save(&db, "s", "S", &rows)?;
    let mut state = AlbumViewState::playlist_default();
    state.sort_key = AlbumSort::TrackNumber;
    assert_eq!(
        open_view(&db, "s", &Default::default(), &state)?
            .entry_ids
            .as_ref(),
        ["two", "tie", "ten", "none"]
    );
    state.sort_key = AlbumSort::Title;
    assert_eq!(
        open_view(&db, "s", &Default::default(), &state)?
            .entry_ids
            .as_ref(),
        ["ten", "two", "none", "tie"]
    );
    Ok(())
}
#[test]
fn drag_reorders_selected_ids_and_duplicate_occurrences_atomically_with_identity_fence()
-> DbResult<()> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("order.sqlite");
    let db = TwilightDb::open(&path)?;
    fixture(&db)?;
    let view = open_playlist(&db, "source", &Default::default())?;
    let intent = PlaylistOrderIntent::capture_drag(&db, &view, 0, &[(0, 202)], 405)?;
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER fail_order BEFORE UPDATE OF position ON playlist_items WHEN OLD.entry_id='e200' BEGIN SELECT RAISE(ABORT,'full disk');END")?;Ok(())})?;
    assert!(reorder_playlist(&db, &intent, None).is_err());
    assert_eq!(get_playlist_items(&db, "source")?[0].entry_id, "e0");
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_order")?;
        Ok(())
    })?;
    assert!(reorder_playlist(&db, &intent, None)?);
    let entries = get_playlist_items(&db, "source")?;
    assert_eq!(entries[203].entry_id, "local");
    assert_eq!(entries[204].entry_id, "e0");
    assert_eq!(entries[406].entry_id, "repeat");
    drop(db);
    let db = TwilightDb::open(&path)?;
    assert_eq!(get_playlist_items(&db, "source")?, entries);
    let view = open_playlist(&db, "source", &Default::default())?;
    let intent = PlaylistOrderIntent::capture_drag(&db, &view, 204, &[], 0)?;
    db.write(|tx|{tx.execute("UPDATE playlist_items SET track_id='reused' WHERE playlist_id='source' AND entry_id='e0'",[])?;Ok(())})?;
    assert!(reorder_playlist(&db, &intent, None).is_err());
    Ok(())
}
#[test]
fn own_playlist_add_is_idempotent_and_aggregate_create_retains_full_snapshot_and_rolls_back()
-> DbResult<()> {
    let db = TwilightDb::open_in_memory()?;
    fixture(&db)?;
    let v = open_playlist(&db, "source", &Default::default())?;
    let members = Members::capture(&db, &v, 0, &[(0, 409)])?;
    assert_eq!(members.edit(&db, Edit::Add("source".into()))?, 0);
    assert!(
        members
            .edit_cancellable(&db, Edit::Move("source".into()), None)
            .is_err()
    );
    let cancel = AtomicBool::new(false);
    let (id, count) = members.aggregate(&db, None, "Mix aggregate", &cancel)?;
    assert_eq!(count, 407);
    let (again, count) = members.aggregate(&db, None, "Mix aggregate", &cancel)?;
    assert_eq!(again, id);
    assert_eq!(count, 0);
    assert!(
        members
            .aggregate(&db, None, "Cancelled", &AtomicBool::new(true))
            .is_err()
    );
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER aggregate_failure BEFORE INSERT ON playlist_items WHEN NEW.playlist_id!='source' BEGIN SELECT RAISE(ABORT,'fixture failure');END")?;Ok(())})?;
    assert!(
        members
            .aggregate(&db, None, "Failed aggregate", &cancel)
            .is_err()
    );
    assert!(
        !twilight_db::personal::list_playlists(&db)?
            .iter()
            .any(|p| p.name == "Failed aggregate")
    );
    Ok(())
}

#[test]
fn missing_local_refs_remain_in_storage_and_resolved_rows_target_actual_library_tracks()
-> DbResult<()> {
    let db = TwilightDb::open_in_memory()?;
    let audio = TrackInput {
        id: "new-recording".into(),
        source: "local".into(),
        file_path: "D:/Restored/recording.flac".into(),
        title: "Winter field".into(),
        artist: "Mira".into(),
        album: "Recovered master".into(),
        codec: "flac".into(),
        duration: 180.,
        source_payload_json: Some(json!({"metadataMatch": {"providerId": "restored"}}).to_string()),
        ..Default::default()
    };
    // The earlier indexed copy must not win the source-order tie: Electron uses
    // title then ID after preferred/lossless.
    let earlier = TrackInput {
        id: "z-copy".into(),
        file_path: "D:/Archive/copy.flac".into(),
        ..audio.clone()
    };
    upsert_tracks(&db, &[earlier, audio])?;
    let rows = [
        item(
            "unmatched",
            json!({"id":"old-bootleg","source":"local","title":"Winter field","artist":"Mira","filePath":"D:/Retired/bootleg.flac","duration":390}),
        ),
        item(
            "relocated",
            json!({"id":"old-disc","source":"local","title":"Winter field","artist":"Mira","filePath":"D:/Retired/disc.wav","duration":181}),
        ),
        item(
            "provider",
            json!({"id":"mock:recording","source":"mock","title":"Online B-side","artist":"Mira","duration":30}),
        ),
    ];
    save(&db, "source", "Mix", &rows)?;
    save(&db, "target", "Saved", &[])?;
    let state = AlbumViewState::playlist_default();
    let v = open_view(&db, "source", &Default::default(), &state)?;
    assert_eq!(v.playlist.item_count, 3);
    assert_eq!(v.entry_ids.as_ref(), ["relocated", "provider"]);
    assert_eq!(v.total_duration, 210.);
    let live = Members::capture(&db, &v, 0, &[])?;
    assert_eq!(live.tracks[0].item.track_id, "old-disc");
    assert_eq!(live.snapshots()?[0]["id"], "new-recording");
    assert_eq!(live.queue()?[0].track_id, "new-recording");
    assert_eq!(
        twilight_db::playlist_view::read_playlist_rows(&db, &v, 0..1)?[0]
            .1
            .queue_item()?
            .track_id,
        "new-recording"
    );
    let rows = twilight_db::playlist_view::read_playlist_rows_with_payload(&db, &v, 0..2)?;
    let (_, restored, payload) = &rows[0];
    assert_eq!(restored.item.track_id, "old-disc");
    assert_eq!(restored.track.as_ref().unwrap().id, "new-recording");
    assert_eq!(
        serde_json::from_str::<Value>(payload.as_deref().unwrap())?["metadataMatch"]["providerId"],
        "restored"
    );
    assert!(rows[1].2.is_none());
    let search = PlaylistQuery {
        search: "Recovered master".into(),
        ..Default::default()
    };
    assert_eq!(
        open_view(&db, "source", &search, &state)?
            .entry_ids
            .as_ref(),
        ["relocated"]
    );
    let mut folder = state.clone();
    folder.filters.folder = Some("D:/Restored".into());
    assert_eq!(
        open_view(&db, "source", &Default::default(), &folder)?
            .entry_ids
            .as_ref(),
        ["relocated"]
    );
    assert_eq!(live.edit(&db, Edit::Move("target".into()))?, 1);
    assert_eq!(
        get_playlist_items(&db, "target")?[0].track_id,
        "new-recording"
    );
    assert_eq!(
        get_playlist_items(&db, "source")?
            .iter()
            .map(|p| p.track_id.as_str())
            .collect::<Vec<_>>(),
        ["old-bootleg", "mock:recording"]
    );
    Ok(())
}
