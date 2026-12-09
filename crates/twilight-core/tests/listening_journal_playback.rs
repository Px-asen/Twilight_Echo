use std::{fs, sync::Arc};
use twilight_core::tae;
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    twilight_db::{
        library::{TrackInput, upsert_tracks},
        queue::read_queue_page,
    },
};
fn wav(path: &std::path::Path) {
    let n = 48_000u32 * 2 * 10;
    let mut data = b"RIFF".to_vec();
    data.extend((36 + n).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16u32.to_le_bytes());
    data.extend(1u16.to_le_bytes());
    data.extend(1u16.to_le_bytes());
    data.extend(48000u32.to_le_bytes());
    data.extend(96000u32.to_le_bytes());
    data.extend(2u16.to_le_bytes());
    data.extend(16u16.to_le_bytes());
    data.extend(b"data");
    data.extend(n.to_le_bytes());
    data.resize(44 + n as usize, 0);
    fs::write(path, data).unwrap()
}
fn confirmed(rt: &TwilightRuntime) -> Result<(), Box<dyn std::error::Error>> {
    let n = rt.app().playback().native().unwrap();
    assert!(
        n.router.committed_config().output.as_str() == "bridge-pcm"
            && n.engine.playback_info()?.output_info.actual_backend == "bridge-pcm"
    );
    Ok(())
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn journal_replay_preserves_the_library_and_never_plays_a_same_id_local_track_for_a_provider()
{
    let d = tempfile::tempdir().unwrap();
    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(d.path(), None)).unwrap();
    let sample = d.path().join("journal.wav");
    wav(&sample);
    rt.app()
        .update_settings(|s| {
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
            s.smtc_enabled = false;
            s.software_volume = 0.;
            s.audio_processing.direct_mode = false;
        })
        .unwrap();
    let engine = Arc::new(tae::Engine::new().unwrap());
    rt.app().attach_native_engine(engine.clone()).unwrap();
    let cfg = tae::OutputConfig {
        output: tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    engine.set_output_backend(&cfg.output).unwrap();
    engine.set_output_device(&cfg.device_id).unwrap();
    engine.set_output_config(&cfg).unwrap();
    rt.app().playback().apply_output_config(cfg).unwrap();
    confirmed(&rt).unwrap();
    let db = rt.app().db();
    upsert_tracks(
        db,
        &["first", "42", "last"]
            .into_iter()
            .map(|id| TrackInput {
                id: id.into(),
                source: "local".into(),
                title: id.into(),
                artist: "Local".into(),
                file_path: {
                    let path = d.path().join(format!("{id}.wav"));
                    fs::copy(&sample, &path).unwrap();
                    path.to_string_lossy().into_owned()
                },
                duration: 10.,
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    db.write(|t|{
        t.execute_batch(r#"INSERT INTO listening_track_stats(stat_key,title,artist,seconds,plays,track_snapshot_json,source_ids_json,updated_at) VALUES
        ('local-stat','Local','Local',42,1,'{"source":"local","id":"42"}','[]',0),
        ('removed-stat','Retired','Local',40,1,'{"source":"local","id":"missing"}','[]',0),
        ('first-stat','First','Local',22,2,'{"source":"local","id":"first"}','[]',0),
        ('provider-stat','Provider','Cloud artist',50,4,'{"source":"retired-provider","id":"42","filePath":"C:/journal/42.wav"}','[{"source":"retired-provider","trackId":"42"}]',0);"#)?;
        Ok(())
    }).unwrap();
    let lookup = rt.app().stats().ranked_tracks_projected(false, 10).unwrap();
    assert!(
        lookup
            .iter()
            .find(|r| r.record.stat_key == "removed-stat")
            .unwrap()
            .resolved_track_id
            .is_none()
    );
    let artists = rt.app().stats().top_artists_projected(10).unwrap();
    assert_eq!(
        artists
            .iter()
            .find(|a| a.record.name == "Cloud artist")
            .unwrap()
            .provider_id
            .as_deref(),
        Some("retired-provider")
    );
    let st = rt
        .play_listening_selection(
            vec!["local-stat".into()],
            true,
            rt.app().playback().snapshot(),
        )
        .await
        .unwrap();
    let w = st.window.unwrap();
    assert_eq!(w.current.unwrap().track_id, "42");
    assert_eq!(w.queue.source_kind, "library");
    assert_eq!(
        read_queue_page(db, &w.queue.id, 0, 8)
            .unwrap()
            .items
            .iter()
            .map(|i| i.track_id.as_str())
            .collect::<Vec<_>>(),
        ["first", "42", "last"]
    );
    // A missing provider must leave the previously acknowledged selection intact.
    assert!(
        rt.play_listening_selection(
            vec!["provider-stat".into()],
            true,
            rt.app().playback().snapshot()
        )
        .await
        .is_err()
    );
    assert_eq!(
        rt.app().playback().snapshot().window.unwrap().queue.id,
        w.queue.id
    );
    let st = rt
        .play_listening_selection(
            vec![
                "first-stat".into(),
                "removed-stat".into(),
                "local-stat".into(),
            ],
            false,
            rt.app().playback().snapshot(),
        )
        .await
        .unwrap();
    let w = st.window.unwrap();
    assert_eq!(w.queue.source_kind, "analytics");
    assert_eq!(
        read_queue_page(db, &w.queue.id, 0, 8)
            .unwrap()
            .items
            .iter()
            .map(|i| i.track_id.as_str())
            .collect::<Vec<_>>(),
        ["first", "42"]
    );
}
