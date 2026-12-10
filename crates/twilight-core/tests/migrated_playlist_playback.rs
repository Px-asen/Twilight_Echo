use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use twilight_core::twilight_db::{library::*, playlist_migration::*, playlist_view::*, queue::*};
use twilight_core::{AppCore, AppCorePaths, PlaybackOrderMode, build_tae_queue_item, tae::Engine};

#[test]
fn migrated_library_queue_retains_current_cue_replaygain_and_sacd_fields() {
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let sql = rusqlite::Connection::open(source.path().join("music-library.sqlite")).unwrap();
    sql.execute_batch("CREATE TABLE tracks(seq INTEGER PRIMARY KEY,id TEXT,file_key TEXT,version INTEGER,payload TEXT);").unwrap();
    for (index, id, extra) in [
        (
            1,
            "cue",
            json!({"cueRange":{"startSeconds":1.25,"endSeconds":3.75,"pregapSeconds":0.},"replayGainTrackGainDb":-3.5,"replayGainAlbumGainDb":-4.25,"replayGainTrackPeak":0.92}),
        ),
        (2, "sacd", json!({"subTrack":"mch:2"})),
    ] {
        let mut payload = json!({"id":id,"source":"local","title":"Source","filePath":"D:/Music/disc.flac","duration":2.5,"format":"flac","bitDepth":24});
        for (key, value) in extra.as_object().unwrap() {
            payload[key] = value.clone();
        }
        sql.execute(
            "INSERT INTO tracks VALUES(?1,?2,'',1,?3)",
            rusqlite::params![index, id, payload.to_string()],
        )
        .unwrap();
    }
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(target.path()).with_legacy_userdata_dir(source.path()),
        None,
        true,
    )
    .unwrap();
    assert!(core.last_legacy_sync_error().is_none());
    let state = core
        .playback()
        .load_tracks(
            &[
                QueueInsertItem {
                    track_id: "cue".into(),
                    snapshot_json: None,
                },
                QueueInsertItem {
                    track_id: "sacd".into(),
                    snapshot_json: None,
                },
            ],
            0,
            PlaybackOrderMode::Sequential,
            "migration",
            false,
        )
        .unwrap();
    let queue = state.window.unwrap().queue;
    let rows = read_queue_page(core.db(), &queue.id, 0, 2).unwrap().items;
    let cue = build_tae_queue_item(core.db(), &rows[0]);
    assert_eq!(cue.cue_start_seconds, Some(1.25));
    assert_eq!(cue.cue_end_seconds, Some(3.75));
    assert_eq!(cue.duration_ms, Some(2500));
    assert_eq!(cue.replay_gain_track_db, Some(-3.5));
    assert_eq!(cue.replay_gain_album_db, Some(-4.25));
    assert_eq!(cue.replay_gain_track_peak, Some(0.92));
    assert_eq!(
        build_tae_queue_item(core.db(), &rows[1])
            .sub_track
            .as_deref(),
        Some("mch:2")
    );
    core.shutdown().unwrap();
}

fn wav(path: &std::path::Path) {
    let n = 44100_u32 * 4 * 5;
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((n + 36).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(44100_u32.to_le_bytes());
    bytes.extend(176400_u32.to_le_bytes());
    bytes.extend(4_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(n.to_le_bytes());
    bytes.resize(44 + n as usize, 0);
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn migrated_snapshot_uses_original_path_and_cue_units_in_native_output_after_id_reuse() {
    let root = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let audio = root.path().join("original.wav");
    wav(&audio);
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(
        AppCorePaths::isolated(target.path()),
        Some(engine.clone()),
        false,
    )
    .unwrap();
    upsert_tracks(
        core.db(),
        &[TrackInput {
            id: "reused".into(),
            source: "local".into(),
            title: "Unrelated replacement".into(),
            file_path: "D:/no-such-replacement.wav".into(),
            duration: 100.,
            ..Default::default()
        }],
    )
    .unwrap();
    std::fs::write(root.path().join("playlists.json"),json!({"version":2,"revision":9,"data":[{"id":"p","name":"保留源","createdAt":"2026-01-01T00:00:00.000Z","trackIds":["reused"],"trackSnapshots":{"reused":{"id":"reused","source":"local","title":"Original","filePath":audio,"duration":2.5,"cueRange":{"startSeconds":1.25,"endSeconds":3.75,"pregapSeconds":0.},"replayGainTrackGainDb":-3.5}}}]}).to_string()).unwrap();
    migrate_from_userdata(core.db(), root.path()).unwrap();
    let view = open_playlist(core.db(), "p", &PlaylistQuery::default()).unwrap();
    assert_eq!(view.total_duration, 2.5);
    let rows = read_playlist_rows(core.db(), &view, 0..1).unwrap();
    assert!(rows[0].1.track.is_none());
    let queue = create_playlist_queue(
        core.db(),
        &view,
        QueueOrder::Original,
        QueuePlayMode::Sequential,
        0,
    )
    .unwrap();
    let entry = read_queue_page(core.db(), &queue.id, 0, 1)
        .unwrap()
        .items
        .remove(0);
    assert!(entry.track.is_none());
    let native = build_tae_queue_item(core.db(), &entry);
    assert_eq!(native.title.as_deref(), Some("Original"));
    assert_eq!(native.cue_start_seconds, Some(1.25));
    assert_eq!(native.cue_end_seconds, Some(3.75));
    assert_eq!(native.duration_ms, Some(2500));
    assert_eq!(native.replay_gain_track_db, Some(-3.5));
    assert!(native.source.ends_with("original.wav"));
    core.playback()
        .load_playlist(&view, 0, PlaybackOrderMode::Sequential)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        core.playback()
            .tick(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64,
            )
            .unwrap();
        if engine.playback_info().unwrap().position > 0.1 {
            break;
        }
        assert!(Instant::now() < deadline, "native output did not advance");
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(
        engine
            .playback_info()
            .unwrap()
            .source
            .ends_with("original.wav")
    );
    core.shutdown().unwrap();
}
