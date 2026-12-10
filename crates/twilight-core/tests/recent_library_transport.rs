//! The whole library-history action through the real coordinator, without starting a GUI.
use serde_json::json;
use std::{
    fs,
    sync::{Arc, atomic::AtomicBool},
};
use twilight_core::{
    PlaybackOrderMode, RecentViewOptions, TwilightRuntime, TwilightRuntimeConfig, tae,
    twilight_db::{self, library::TrackInput, queue::QueueInsertItem},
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
async fn mixed_history_reloads_stale_identity_and_replays_later_local_page()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let mut cfg = TwilightRuntimeConfig::isolated(tmp.path().join("profile"), None);
    cfg.bundled_plugins_dir = Some(tmp.path().join("none"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg)?;
    let db = rt.app().db();
    let sample = tmp.path().join("silent.wav");
    wav(&sample);
    let mut rows = Vec::new();
    for i in 0..204 {
        let name = format!("file-{i:03}");
        let path = tmp.path().join(format!("{name}.wav"));
        fs::hard_link(&sample, &path)?;
        rows.push(TrackInput {
            id: name.clone(),
            file_path: path.to_string_lossy().into_owned(),
            source: "local".into(),
            title: name,
            artist: "Probe".into(),
            duration: 10.,
            codec: "WAV".into(),
            sample_rate: Some(48000),
            ..Default::default()
        });
    }
    twilight_db::library::upsert_tracks(db, &rows)?;
    db.write(|tx|{for (i,row) in rows.iter().enumerate(){tx.execute("INSERT INTO listening_track_stats(stat_key,last_played_at,updated_at,track_snapshot_json) VALUES(?1,?2,1,?3)",(&row.id,1000-i as i64,json!({"id":row.id,"source":"local"}).to_string()))?;}
        for (id,src) in [("old-service","gone"),("radio:missing","radio"),("podcast:missing","podcast"),("missing-file","local")]{
            tx.execute("INSERT INTO listening_track_stats(stat_key,last_played_at,updated_at,track_snapshot_json) VALUES(?1,2,1,?2)",(id,json!({"id":id,"source":src,"title":"retained","filePath":"NEVER-OPEN-HISTORY-PATH","streamUrl":"NEVER-OPEN-HISTORY-URL"}).to_string()))?;
        }Ok(())})?;
    rt.app().update_settings(|s| {
        s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
        s.smtc_enabled = false;
        s.software_volume = 0.;
        s.audio_processing.direct_mode = false;
    })?;
    let e = Arc::new(tae::Engine::new()?);
    rt.app().attach_native_engine(e.clone())?;
    let c = tae::OutputConfig {
        output: tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    e.set_output_backend(&c.output)?;
    e.set_output_device(&c.device_id)?;
    e.set_output_config(&c)?;
    rt.app().playback().apply_output_config(c)?;
    confirmed(&rt)?;
    rt.app().playback().load_tracks(
        &[QueueInsertItem {
            track_id: "file-000".into(),
            snapshot_json: None,
        }],
        0,
        PlaybackOrderMode::ListLoop,
        "initial",
        false,
    )?;
    let opt = RecentViewOptions::history_defaults();
    let f = Arc::new(AtomicBool::new(false));
    // The online home is a six-record display snapshot, not an alias for the full Recent page.
    let (dashboard,stamp)=rt.online_dashboard_recent()?;
    let ids=dashboard.iter().map(|r|r["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(ids,(0..6).map(|i|format!("file-{i:03}")).collect::<Vec<_>>());
    let home=rt.open_dashboard_history(stamp,&ids,&f).await?;
    assert_eq!(home.total,6);
    let mut other=ids.clone();other.swap(0,1); assert!(rt.open_dashboard_history(stamp,&other,&f).await.is_err());
    assert!(rt.open_dashboard_history([stamp[0],stamp[1]+1],&ids,&f).await.is_err());
    rt.close_provider_browse(&home.scope).await?;
    let (first, _) = rt.open_recent_history("all", &opt, &f).await?;
    assert_eq!(first.total, 208);
    // Move the selected recording from ordinal 0 to 1 after the view was captured.
    db.write(|tx| {
        tx.execute(
            "UPDATE listening_track_stats SET last_played_at=2000 WHERE stat_key='file-001'",
            [],
        )?;
        Ok(())
    })?;
    let mixed = rt
        .play_browse_recording(
            first.scope.clone(),
            0,
            "file-000".into(),
            json!({}),
            false,
            f.clone(),
        )
        .await?;
    confirmed(&rt)?;
    let mixed = mixed.window.unwrap();
    assert_eq!(mixed.queue.index, 1);
    assert_eq!(mixed.queue.total, 208);
    assert_eq!(mixed.queue.source_kind, "library");
    assert_eq!(mixed.current.unwrap().track_id, "file-000");
    let tail = twilight_db::queue::read_queue_page(db, &mixed.queue.id, 204, 4)?;
    assert_eq!(tail.items.len(), 4);
    for item in tail.items {
        let raw = item.snapshot_json.unwrap();
        assert!(!raw.contains("NEVER-OPEN-HISTORY"));
    }
    let (local, _) = rt.open_recent_history("local", &opt, &f).await?;
    let later = rt
        .provider_browse_window(&local.scope, 200, 5, &json!({}), &f)
        .await?;
    let desired = later.items[1]["id"].as_str().unwrap();
    let result = rt
        .play_browse_recording(
            local.scope.clone(),
            201,
            desired.into(),
            json!({}),
            false,
            f.clone(),
        )
        .await?;
    assert_eq!(result.play_mode, PlaybackOrderMode::ListLoop);
    let q = result.window.unwrap();
    assert_ne!(q.queue.id, mixed.queue.id);
    assert_eq!(q.queue.total, 205);
    assert_eq!(q.current.unwrap().track_id, desired);
    assert_eq!(q.queue.index, 201);
    let status = rt
        .play_browse_recording(
            local.scope.clone(),
            204,
            "missing-file".into(),
            json!({}),
            false,
            f.clone(),
        )
        .await;
    assert!(status.is_err());
    assert_eq!(
        rt.app().playback().snapshot().window.unwrap().queue.id,
        q.queue.id
    );
    confirmed(&rt)?;
    rt.app().playback().pause()?;
    rt.close_provider_browse(&first.scope).await?;
    rt.close_provider_browse(&local.scope).await?;
    rt.shutdown_async().await?;
    Ok(())
}
