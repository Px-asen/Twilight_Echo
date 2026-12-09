//! Real native decoder, real loopback TLS, two independent memory receivers. No DAC.
use std::{path::Path, sync::Arc, time::Duration};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    hub::{SyncGroupCreateMember, SyncGroupCreateRequest, ZoneTransportCommand},
};
use twilight_db::library::{TrackInput, upsert_tracks};
#[path = "support/zone_receiver.rs"]
mod receivers;
use receivers::*;

fn wave(root: &Path, id: &str, sample: i16, seconds: u32) -> TrackInput {
    let path = root.join(format!("{id}.wav"));
    let mut w = b"RIFF".to_vec();
    let size = seconds * 48000 * 4;
    w.extend((36 + size).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(48000u32.to_le_bytes());
    w.extend(192000u32.to_le_bytes());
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
        sample_rate: Some(48000),
        bits_per_sample: Some(16),
        channels: Some(2),
        codec: "WAV".into(),
        source: "local".into(),
        ..Default::default()
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 5)]
async fn two_receivers_keep_one_clock_through_two_exact_pcm_boundaries() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("none"));
    let rt = TwilightRuntime::new(cfg).unwrap();
    let songs = [
        wave(root, "A", 8192, 3),
        wave(root, "B", -12000, 3),
        wave(root, "C", 4096, 3),
    ];
    upsert_tracks(rt.app().db(), &songs).unwrap();
    let a = MemoryReceiver::metered(true);
    let b = MemoryReceiver::metered(true);
    let mut sa = server(root, "A", Arc::clone(&a)).await;
    let mut sb = server(root, "B", Arc::clone(&b)).await;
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
    let group = rt
        .create_sync_group(SyncGroupCreateRequest {
            name: "PCM".into(),
            source_zone_id: za.clone(),
            members: [za, zb]
                .map(|id| SyncGroupCreateMember {
                    zone_id: id,
                    downstream_delay_ms: 0.,
                })
                .to_vec(),
        })
        .await
        .unwrap();
    assert_eq!(
        group
            .queue_items
            .iter()
            .map(|q| q.track_id.as_str())
            .collect::<Vec<_>>(),
        ["A", "B", "C"]
    );
    rt.group_transport(&group.id, ZoneTransportCommand::Play)
        .await
        .unwrap();
    let mut seen = Vec::new();
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let s = rt.list_sync_groups_for_wall().await.remove(0);
            assert!(s.error.is_none(), "{:?}", s.error);
            if seen.last() != s.queue_index.as_ref() {
                seen.push(s.queue_index.unwrap());
            }
            if s.phase == twilight_core::twilight_bridge::SyncGroupPhase::Completed
                && s.queue_index == Some(2)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("group did not finish its third source");
    assert_eq!(seen, [0, 1, 2]);
    for sink in [&a, &b] {
        let s = sink.state.lock();
        eprintln!(
            "native PCM: {} frames; arms {}; sign change frames {:?}; near-zero samples {}",
            s.lifetime_frames, s.arms, s.transitions, s.silent_after_start
        );
        assert_eq!(s.arms, 1, "a track change must not be a new timed start");
        assert_eq!(
            s.transitions.iter().map(|&(_, v)| v).collect::<Vec<_>>(),
            [1, -1, 1]
        );
        assert!(
            s.transitions[1].0.abs_diff(144000) <= 1 && s.transitions[2].0.abs_diff(288000) <= 1,
            "unexpected native PCM boundaries"
        );
        let tail = s.lifetime_frames - 1 - s.last_nonzero.unwrap();
        assert_eq!(s.last_nonzero, Some(431999), "audio duration on the wire");
        assert!(
            s.silent_after_start.saturating_sub(tail) <= 4,
            "inserted silence between sources; native end padding={tail}"
        );
    }
    rt.shutdown_async().await.unwrap();
    sa.shutdown().await;
    sb.shutdown().await;
}

fn music(root: &Path, name: &str, right: bool) -> TrackInput {
    let t = wave(root, name, 0, 48);
    let mut data = std::fs::read(&t.file_path).unwrap();
    let pi = std::f64::consts::TAU;
    for (i, frame) in data[44..].chunks_exact_mut(4).enumerate() {
        let t = i as f64 / 48000.;
        let beat = t % 0.5;
        let kick = if beat < 0.035 {
            let k = (-beat * 120.).exp();
            k * (0.82 * (pi * 110. * t).sin() + 0.3 * (pi * 1760. * t).sin())
        } else {
            0.
        };
        let x = ((0.25 * (pi * 220. * t).sin() + 0.19 * (pi * 330. * t).sin() + kick)
            .clamp(-0.95, 0.95)
            * 22500.) as i16;
        let offset = if right { 2 } else { 0 };
        frame[offset..offset + 2].copy_from_slice(&x.to_le_bytes());
    }
    std::fs::write(&t.file_path, data).unwrap();
    t
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn group_blends_two_channels_after_every_native_member_is_ready() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("none"));
    let rt = TwilightRuntime::new(cfg).unwrap();
    upsert_tracks(
        rt.app().db(),
        &[music(root, "A", false), music(root, "B", true)],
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
            name: "mix".into(),
            source_zone_id: za.clone(),
            members: [za, zb]
                .map(|zone_id| SyncGroupCreateMember {
                    zone_id,
                    downstream_delay_ms: 0.,
                })
                .to_vec(),
        })
        .await
        .unwrap();
    rt.set_group_automix(&g.id, twilight_core::hub::GroupAutoMixMode::Natural)
        .await
        .unwrap();
    rt.group_transport(&g.id, ZoneTransportCommand::Play)
        .await
        .unwrap();
    let mut states = Vec::new();let mut prior=0;
    tokio::time::timeout(Duration::from_secs(58), async {
        loop {
            let s = rt.list_sync_groups_for_wall().await.remove(0);
            if s.position_secs as u32>prior+3{prior=s.position_secs as u32;eprintln!("group {prior}s phase {:?} mix {:?} reason={:?} arms={}",s.phase,s.mix_state,s.mix_reason,a.state.lock().arms);}let obs = format!("{}:{}", s.mix_state, s.mix_reason);
            if states.last() != Some(&obs) {
                eprintln!("state: {obs}");
                states.push(obs);
            }
            assert!(s.error.is_none(), "group failed: {:?}", s.error);
            assert_ne!(s.mix_state, "degraded", "{}", s.mix_reason);
            if s.queue_index == Some(1) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(35)).await;
        }
    })
    .await
    .expect("native mixed boundary did not arrive");
    let (left, right) = (a.state.lock().stereo_overlap, b.state.lock().stereo_overlap);
    assert!(
        states.iter().any(|s| s.starts_with("ready:")) && left > 1024 && right > 1024,
        "{states:?} {left}/{right}"
    );
    assert_eq!(a.state.lock().arms, 1);
    assert_eq!(b.state.lock().arms, 1);
    eprintln!(
        "both mono source channels simultaneously active in {left}/{right} real PCM frames; no rearm"
    );
    rt.group_transport(&g.id, ZoneTransportCommand::Pause)
        .await
        .unwrap();
    rt.shutdown_async().await.unwrap();
    sa.shutdown().await;
    sb.shutdown().await;
}
