//! Integration tests for SyncGroup AutoMix execution, coordinator/cache sharing,
//! asymmetric DSP fencing & short-track fallback, transport resets, and failure safety.
use std::{path::Path, time::Duration};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    hub::{
        GroupAutoMixMode, SyncGroupCreateMember, SyncGroupCreateRequest, ZoneDspPatch,
        ZoneTransportCommand,
    },
    twilight_bridge::SyncGroupPhase,
};
use twilight_db::library::{TrackInput, upsert_tracks};

#[path = "support/zone_receiver.rs"]
#[allow(dead_code)]
mod receivers;
use receivers::*;

fn wave(root: &Path, id: &str, sample: i16, seconds: u32) -> TrackInput {
    let path = root.join(format!("{id}.wav"));
    let mut w = b"RIFF".to_vec();
    let size = seconds * 48_000 * 4;
    w.extend((36 + size).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(48_000u32.to_le_bytes());
    w.extend(192_000u32.to_le_bytes());
    w.extend(4u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend(size.to_le_bytes());
    w.extend(sample.to_le_bytes().into_iter().cycle().take(size as usize));
    std::fs::write(&path, w).unwrap();
    TrackInput {
        id: id.into(),
        title: id.into(),
        file_key: id.into(),
        file_path: path.to_string_lossy().into(),
        artist: "Synthetic".into(),
        duration: seconds as f64,
        sample_rate: Some(48_000),
        bits_per_sample: Some(16),
        channels: Some(2),
        codec: "WAV".into(),
        source: "local".into(),
        ..Default::default()
    }
}

fn music(root: &Path, name: &str, right: bool, seconds: u32) -> TrackInput {
    let t = wave(root, name, 0, seconds);
    let mut data = std::fs::read(&t.file_path).unwrap();
    let pi = std::f64::consts::TAU;
    for (i, frame) in data[44..].chunks_exact_mut(4).enumerate() {
        let t = i as f64 / 48_000.0;
        let beat = t % 0.5;
        let kick = if beat < 0.035 {
            let k = (-beat * 120.0).exp();
            k * (0.82 * (pi * 110.0 * t).sin() + 0.3 * (pi * 1760.0 * t).sin())
        } else {
            0.0
        };
        let x = ((0.25 * (pi * 220.0 * t).sin() + 0.19 * (pi * 330.0 * t).sin() + kick)
            .clamp(-0.95, 0.95)
            * 22_500.0) as i16;
        let offset = if right { 2 } else { 0 };
        frame[offset..offset + 2].copy_from_slice(&x.to_le_bytes());
    }
    std::fs::write(&t.file_path, data).unwrap();
    t
}

#[tokio::test(flavor = "multi_thread", worker_threads = 5)]
async fn dj_mode_three_track_automix_persists_window_cache_and_tracks_last_track_off() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("none"));
    let rt = TwilightRuntime::new(cfg).unwrap();
    upsert_tracks(
        rt.app().db(),
        &[
            music(root, "A", false, 100),
            music(root, "B", true, 48),
            music(root, "C", false, 30),
        ],
    )
    .unwrap();

    let a = MemoryReceiver::metered(true);
    let b = MemoryReceiver::metered(true);
    let mut sa = server(root, "A", a.clone()).await;
    let mut sb = server(root, "B", b.clone()).await;
    let za = rt
        .create_zone("A", Some(&sa.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap()
        .zone_id;
    let zb = rt
        .create_zone("B", Some(&sb.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap()
        .zone_id;
    rt.zone_load_queue_from_query(&za, "").await.unwrap();
    let g = rt
        .create_sync_group(SyncGroupCreateRequest {
            name: "dj-mix".into(),
            source_zone_id: za.clone(),
            members: [za, zb]
                .map(|zone_id| SyncGroupCreateMember {
                    zone_id,
                    downstream_delay_ms: 0.0,
                })
                .to_vec(),
        })
        .await
        .unwrap();
    assert!(g.automix_available);

    let g_dj = rt
        .set_group_automix(&g.id, GroupAutoMixMode::Dj)
        .await
        .unwrap();
    assert_eq!(g_dj.automix_mode, GroupAutoMixMode::Dj);
    assert!(!g_dj.playing);
    assert_eq!(g_dj.phase, SyncGroupPhase::Paused);
    assert_eq!(g_dj.mix_state, "preparing");
    assert!(g_dj.mix_reason.is_empty());

    // Play from 0.0 so debug-mode multi-window DJ analysis finishes well ahead of the DJ cut boundary.
    rt.group_transport(&g.id, ZoneTransportCommand::Play)
        .await
        .unwrap();

    let mut states = Vec::new();
    let mut saw_telemetry = false;
    tokio::time::timeout(Duration::from_secs(140), async {
        loop {
            let s = rt.list_sync_groups_for_wall().await.remove(0);
            let obs = format!("{}:{}", s.mix_state, s.mix_reason);
            if states.last() != Some(&obs) {
                states.push(obs);
            }
            assert!(s.error.is_none(), "group failed: {:?}", s.error);
            assert_ne!(s.mix_state, "degraded", "pos={:.3} {}", s.position_secs, s.mix_reason);
            if !s.mix_strategy.is_empty() && s.mix_duration_seconds > 0.0 {
                saw_telemetry = true;
            }
            if s.queue_index == Some(1) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(35)).await;
        }
    })
    .await
    .expect("first DJ transition did not complete");

    assert!(saw_telemetry, "expected AutoMix strategy/duration telemetry");
    assert!(
        states.iter().any(|s| s.starts_with("ready:")),
        "expected ready state before promotion: {states:?}"
    );
    assert!(a.state.lock().stereo_overlap > 1024);
    assert!(b.state.lock().stereo_overlap > 1024);

    // Verify group_automix_coordinator wired persistent TwilightAutoMixWindowCache.
    let cache_path = rt.app().paths().data_dir.join("twilight-automix-windows.json");
    assert!(
        cache_path.is_file(),
        "expected persistent twilight-automix-windows.json at {}",
        cache_path.display()
    );
    let cache_raw = std::fs::read_to_string(&cache_path).unwrap();
    assert!(cache_raw.contains("entries"));

    // Seek near the start of track 1 (48s, both windows cached) so analyzing C (30s, 1 window) finishes well ahead of DJ cut.
    rt.group_transport(&g.id, ZoneTransportCommand::Seek(2.0))
        .await
        .unwrap();
    let arms_after_seek = (a.state.lock().arms, b.state.lock().arms);
    tokio::time::timeout(Duration::from_secs(75), async {
        loop {
            let s = rt.list_sync_groups_for_wall().await.remove(0);
            assert!(s.error.is_none(), "second transition failed: {:?}", s.error);
            assert_ne!(s.mix_state, "degraded", "{}", s.mix_reason);
            if s.queue_index == Some(2) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(35)).await;
        }
    })
    .await
    .expect("second DJ transition did not reach last track");

    // No extra re-arm during continuous transition from track 1 to track 2.
    assert_eq!(a.state.lock().arms, arms_after_seek.0);
    assert_eq!(b.state.lock().arms, arms_after_seek.1);

    // Wait briefly for supervisor tick on last track (items.len() < 2) -> mix_state == "off".
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let s = rt.list_sync_groups_for_wall().await.remove(0);
            if s.mix_state == "off" && s.mix_reason == "no_next_track" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("last track must report mix_state == 'off' with reason 'no_next_track'");

    rt.group_transport(&g.id, ZoneTransportCommand::Pause)
        .await
        .unwrap();
    rt.shutdown_async().await.unwrap();
    sa.shutdown().await;
    sb.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 5)]
async fn short_track_asymmetric_dsp_fence_and_transport_resets() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("none"));
    let rt = TwilightRuntime::new(cfg).unwrap();
    upsert_tracks(
        rt.app().db(),
        &[
            wave(root, "S1", 6000, 3),
            wave(root, "S2", -9000, 3),
            wave(root, "S3", 3000, 3),
        ],
    )
    .unwrap();

    let a = MemoryReceiver::metered(true);
    let b = MemoryReceiver::metered(true);
    let mut sa = server(root, "A", a.clone()).await;
    let mut sb = server(root, "B", b.clone()).await;
    let za = rt
        .create_zone("A", Some(&sa.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap()
        .zone_id;
    let zb = rt
        .create_zone("B", Some(&sb.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap()
        .zone_id;
    rt.zone_load_queue_from_query(&za, "").await.unwrap();
    let g = rt
        .create_sync_group(SyncGroupCreateRequest {
            name: "short-dsp".into(),
            source_zone_id: za.clone(),
            members: vec![
                SyncGroupCreateMember {
                    zone_id: za.clone(),
                    downstream_delay_ms: 15.0,
                },
                SyncGroupCreateMember {
                    zone_id: zb,
                    downstream_delay_ms: 0.0,
                },
            ],
        })
        .await
        .unwrap();

    rt.set_group_automix(&g.id, GroupAutoMixMode::Natural)
        .await
        .unwrap();
    rt.group_transport(&g.id, ZoneTransportCommand::Play)
        .await
        .unwrap();

    // Mutate DSP on one grouped member while playing: must fence (pause + resume) cleanly.
    let before_cancels = a.state.lock().cancels;
    rt.zone_dsp_update(
        &za,
        ZoneDspPatch {
            eq_enabled: Some(true),
            loudnorm_enabled: Some(true),
            limiter_enabled: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(
        a.state.lock().cancels > before_cancels,
        "zone_dsp_update must fence active SyncGroup"
    );
    let after_fence = rt.list_sync_groups_detailed().await.remove(0);
    assert!(after_fence.playing);
    assert_eq!(after_fence.members[0].downstream_delay_ms, 15.0);
    assert_eq!(after_fence.members[1].downstream_delay_ms, 0.0);
    let arms_at_resume = a.state.lock().arms;

    // All 3 short tracks must fall back cleanly and promote with asymmetric delays without 1ms skew errors.
    let mut seen = Vec::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let s = rt.list_sync_groups_for_wall().await.remove(0);
            assert!(s.error.is_none(), "short track failed: {:?}", s.error);
            if seen.last() != s.queue_index.as_ref() {
                seen.push(s.queue_index.unwrap());
            }
            if s.phase == SyncGroupPhase::Completed && s.queue_index == Some(2) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("short tracks with asymmetric DSP did not complete");
    assert_eq!(seen, [0, 1, 2]);
    assert_eq!(
        a.state.lock().arms,
        arms_at_resume,
        "gapless fallback across short tracks must keep single arm"
    );

    // Verify Pause / Next / set_group_automix reset mix_state & mix_reason cleanly.
    rt.group_transport(&g.id, ZoneTransportCommand::Next)
        .await
        .unwrap();
    let after_next = rt.list_sync_groups_detailed().await.remove(0);
    assert!(after_next.playing);
    assert_eq!(after_next.mix_state, "preparing");
    assert!(after_next.mix_reason.is_empty());

    rt.group_transport(&g.id, ZoneTransportCommand::Pause)
        .await
        .unwrap();
    let after_pause = rt.list_sync_groups_detailed().await.remove(0);
    assert!(!after_pause.playing);
    assert_eq!(after_pause.mix_state, "preparing");
    assert!(after_pause.mix_reason.is_empty());

    let after_off = rt
        .set_group_automix(&g.id, GroupAutoMixMode::Off)
        .await
        .unwrap();
    assert_eq!(after_off.automix_mode, GroupAutoMixMode::Off);
    assert_eq!(after_off.mix_state, "off");
    assert!(after_off.mix_reason.is_empty());

    rt.shutdown_async().await.unwrap();
    sa.shutdown().await;
    sb.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn member_disconnect_during_automix_silences_and_updates_availability() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("none"));
    let rt = TwilightRuntime::new(cfg).unwrap();
    upsert_tracks(
        rt.app().db(),
        &[music(root, "M1", false, 48), music(root, "M2", true, 48)],
    )
    .unwrap();

    let a = MemoryReceiver::metered(true);
    let b = MemoryReceiver::metered(true);
    let mut sa = server(root, "A", a.clone()).await;
    let mut sb = server(root, "B", b.clone()).await;
    let za = rt
        .create_zone("A", Some(&sa.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap()
        .zone_id;
    let zb = rt
        .create_zone("B", Some(&sb.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap()
        .zone_id;
    rt.zone_load_queue_from_query(&za, "").await.unwrap();
    let g = rt
        .create_sync_group(SyncGroupCreateRequest {
            name: "disconnect-mix".into(),
            source_zone_id: za.clone(),
            members: [za, zb]
                .map(|zone_id| SyncGroupCreateMember {
                    zone_id,
                    downstream_delay_ms: 0.0,
                })
                .to_vec(),
        })
        .await
        .unwrap();
    rt.set_group_automix(&g.id, GroupAutoMixMode::Natural)
        .await
        .unwrap();
    rt.group_transport(&g.id, ZoneTransportCommand::Play)
        .await
        .unwrap();

    tokio::time::timeout(Duration::from_secs(45), async {
        loop {
            let s = rt.list_sync_groups_for_wall().await.remove(0);
            assert!(s.error.is_none(), "{:?}", s.error);
            if s.mix_state == "ready" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(35)).await;
        }
    })
    .await
    .expect("AutoMix did not reach ready state before disconnect");

    let before_cancels = a.state.lock().cancels;
    sb.shutdown().await;

    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            let s = rt.list_sync_groups_detailed().await.remove(0);
            if !s.playing && a.state.lock().cancels > before_cancels {
                assert_eq!(s.phase, SyncGroupPhase::Failed);
                assert!(s.error.is_some());
                assert!(!s.automix_available);
                break;
            }
            tokio::time::sleep(Duration::from_millis(35)).await;
        }
    })
    .await
    .expect("surviving member did not silence on member disconnect during AutoMix");

    let _ = rt.shutdown_async().await;
    sa.shutdown().await;
}
