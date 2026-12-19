use std::{path::Path, sync::Arc, time::Duration};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    hub::{ZoneHandoffRequest, ZoneTransportCommand as Cmd},
};
use twilight_db::library::{TrackInput, upsert_tracks};
#[path = "support/zone_receiver.rs"]
mod support;
use support::*;

async fn until(label: &str, condition: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(4), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(12)).await;
        }
    })
    .await
    .expect(label);
}
fn source(root: &Path, id: &str, sample: i16) -> TrackInput {
    let path = root.join(format!("{id}.wav"));
    silence(&path);
    let mut wav = std::fs::read(&path).unwrap();
    for out in wav[44..].chunks_exact_mut(2) {
        out.copy_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(&path, wav).unwrap();
    TrackInput {
        id: id.into(),
        file_key: id.into(),
        title: id.into(),
        artist: "测试内存资料".into(),
        file_path: path.to_string_lossy().into(),
        duration: 4.,
        sample_rate: Some(48000),
        bits_per_sample: Some(16),
        channels: Some(2),
        codec: "WAV".into(),
        source: "local".into(),
        ..Default::default()
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rejected_zone_checkpoint_keeps_the_deck_and_scanner_alive_for_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("no-plugins"));
    let blocked = cfg.paths.data_dir.join("zones-sessions.json.tmp");
    let rt = TwilightRuntime::new(cfg.clone()).unwrap();
    upsert_tracks(rt.app().db(), &[source(root, "Checkpoint", 8192)]).unwrap();
    let sink = MemoryReceiver::metered(false);
    let mut peer = server(root, "retry", sink.clone()).await;
    let uri = peer.uri_for_host("127.0.0.1").to_uri_string();
    let id = rt.create_zone("Retry", Some(&uri)).await.unwrap().zone_id;
    rt.zone_load_queue_from_query(&id, "Checkpoint").await.unwrap();
    rt.zone_transport(&id, Cmd::Play).await.unwrap();
    until("first PCM", || sink.state.lock().peak > 0.01).await;
    std::fs::create_dir(&blocked).unwrap();
    assert!(rt.shutdown_async().await.is_err());
    let frames = sink.state.lock().lifetime_frames;
    until("still playing after rejected exit", || sink.state.lock().lifetime_frames > frames).await;
    assert_eq!(rt.app().scan_service().maintain_files(|| 7).unwrap().0, 7);
    std::fs::remove_dir(&blocked).unwrap();
    rt.zone_transport(&id, Cmd::SetVolume(0.25)).await.unwrap();
    rt.shutdown_async().await.unwrap();
    drop(rt);
    let cold = TwilightRuntime::new(cfg).unwrap();
    let zone = cold.list_zones().await.zones.into_iter().find(|z| z.id == id).unwrap();
    assert!(!zone.playing);
    assert_eq!(zone.volume, 0.25);
    cold.shutdown_async().await.unwrap();
    peer.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn independent_deck_uses_exact_peer_and_outputs_what_the_controls_select() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("no-plugins"));
    let rt = TwilightRuntime::new(cfg.clone()).unwrap();
    upsert_tracks(
        rt.app().db(),
        &[source(root, "Pass A", 8192), source(root, "Pass B", -16384)],
    )
    .unwrap();
    let a = MemoryReceiver::metered(false);
    let b = MemoryReceiver::metered(false);
    let mut sa = server(root, "study", Arc::clone(&a)).await;
    let mut sb = server(root, "living", Arc::clone(&b)).await;
    let a_id = rt
        .create_zone("书房", Some(&sa.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap()
        .zone_id;
    let b_id = rt
        .create_zone("客厅", Some(&sb.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap()
        .zone_id;
    assert!(rt.zone_transport(&a_id, Cmd::Play).await.is_err());
    rt.zone_load_queue_from_query(&a_id, "Pass").await.unwrap();
    rt.select_zone(&b_id).await.unwrap(); // the clicked deck, not the global selection, owns the stream
    rt.zone_transport(&a_id, Cmd::Play).await.unwrap();
    until("first PCM", || a.state.lock().peak > 0.01).await;
    let reg = rt.list_zones().await;
    let z = reg.zones.iter().find(|z| z.id == a_id).unwrap();
    assert!(z.playing && !z.adaptive_supported);
    assert_eq!(reg.selected_zone_id.as_deref(), Some(b_id.as_str()));
    assert_eq!(b.state.lock().lifetime_frames, 0);
    let initial_index = z.queue_index.unwrap();
    let first_sign = a.state.lock().mixed_sign;
    let first_peak = a.state.lock().peak;
    rt.zone_transport(&a_id, Cmd::SetVolume(0.20))
        .await
        .unwrap();
    until("real gain at receiver", || {
        let p = a.state.lock().peak;
        p > 0.0 && p < first_peak * 0.7
    })
    .await;
    rt.zone_transport(&a_id, Cmd::Seek(1.25)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(90)).await;
    let pos = rt
        .list_zones()
        .await
        .zones
        .into_iter()
        .find(|z| z.id == a_id)
        .unwrap()
        .position_secs;
    assert!((1.24..2.).contains(&pos), "{pos}");
    rt.zone_transport(&a_id, Cmd::Next).await.unwrap();
    until("next file's opposite sign", || {
        a.state.lock().mixed_sign == -first_sign
    })
    .await;
    rt.zone_transport(&a_id, Cmd::Pause).await.unwrap();
    let paused = a.state.lock().lifetime_frames;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(paused, a.state.lock().lifetime_frames);
    rt.zone_transport(&a_id, Cmd::Previous).await.unwrap();
    until("previous starts from paused", || {
        a.state.lock().mixed_sign == first_sign
    })
    .await;
    rt.handoff_zone(ZoneHandoffRequest {
        source_zone_id: a_id.clone(),
        target_zone_id: b_id.clone(),
        replace_existing: false,
        resume_playback: true,
    })
    .await
    .unwrap();
    until("handoff really changes receiver", || {
        b.state.lock().mixed_sign == first_sign
    })
    .await;
    let stopped = a.state.lock().lifetime_frames;
    let reg = rt.list_zones().await;
    assert!(!reg.zones.iter().find(|z| z.id == a_id).unwrap().playing);
    assert!(reg.zones.iter().find(|z| z.id == b_id).unwrap().playing);
    assert_eq!(
        reg.zones.iter().find(|z| z.id == b_id).unwrap().queue_index,
        Some(initial_index)
    );
    assert!(a.state.lock().flushes >= 4);
    // Seek near the boundary and let the source finish without external UI polling.
    rt.zone_transport(&b_id, Cmd::Seek(3.7)).await.unwrap();
    until("natural advance to next file", || {
        b.state.lock().mixed_sign == -first_sign
    })
    .await;
    rt.zone_transport(&b_id, Cmd::Seek(3.8)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let snapshot = rt.list_zones().await;
            let z = snapshot.zones.iter().find(|z| z.id == b_id).unwrap();
            if !z.playing && z.queue_index == Some(1) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("final zone queue should end");
    rt.zone_transport(&b_id, Cmd::Play).await.unwrap();
    sb.shutdown().await;
    tokio::time::timeout(Duration::from_secs(4), async {
        while rt
            .list_zones()
            .await
            .zones
            .iter()
            .find(|z| z.id == b_id)
            .unwrap()
            .playing
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(rt.zone_transport(&b_id, Cmd::Play).await.is_err());
    assert_eq!(stopped, a.state.lock().lifetime_frames);
    eprintln!(
        "independent: {first_peak:.4} peak, seek={pos:.3}s, selected receiver only; first {}, second {} real PCM frames",
        a.state.lock().lifetime_frames,
        b.state.lock().lifetime_frames
    );
    rt.shutdown_async().await.unwrap();
    drop(rt);
    let restarted = TwilightRuntime::new(cfg).unwrap();
    let walls = restarted.list_zones().await;
    let restored = walls.zones.iter().find(|z| z.id == b_id).unwrap();
    assert_eq!(walls.selected_zone_id.as_deref(), Some(b_id.as_str()));
    assert_eq!(restored.queue_total, 2);
    assert!(!restored.playing && !restored.connected);
    assert_eq!(
        walls.zones.iter().find(|z| z.id == a_id).unwrap().volume,
        0.20
    );
    restarted.shutdown_async().await.unwrap();
    drop(restarted);
    sa.shutdown().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn group_transport_moves_both_pcm_lanes_together() {
    use twilight_core::hub::{SyncGroupCreateMember, SyncGroupCreateRequest};
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("none"));
    let rt = TwilightRuntime::new(cfg.clone()).unwrap();
    upsert_tracks(
        rt.app().db(),
        &[
            source(root, "Group A", 8192),
            source(root, "Group B", -16384),
        ],
    )
    .unwrap();
    let a = MemoryReceiver::metered(true);
    let b = MemoryReceiver::metered(true);
    let mut sa = server(root, "left", a.clone()).await;
    let mut sb = server(root, "right", b.clone()).await;
    let x = rt
        .create_zone("书房", Some(&sa.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap()
        .zone_id;
    let y = rt
        .create_zone("客厅", Some(&sb.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap()
        .zone_id;
    rt.zone_load_queue_from_query(&x, "Group").await.unwrap();
    rt.set_zone_volume_trim(&y, -6.).await.unwrap();
    let g = rt
        .create_sync_group(SyncGroupCreateRequest {
            name: "一起".into(),
            source_zone_id: x.clone(),
            members: vec![
                SyncGroupCreateMember {
                    zone_id: x.clone(),
                    downstream_delay_ms: 0.,
                },
                SyncGroupCreateMember {
                    zone_id: y.clone(),
                    downstream_delay_ms: 4.,
                },
            ],
        })
        .await
        .unwrap();
    rt.group_transport(&g.id, Cmd::Play).await.unwrap();
    until("both nonzero", || {
        a.state.lock().peak > 0.05 && b.state.lock().peak > 0.01
    })
    .await;
    let p = a.state.lock().peak;
    let q = b.state.lock().peak;
    let first = a.state.lock().mixed_sign;
    assert!(
        (q / p - 10.0_f32.powf(-6. / 20.)).abs() < 0.04,
        "trim measured {p} {q}"
    );
    rt.group_transport(&g.id, Cmd::SetVolume(0.25))
        .await
        .unwrap();
    until("both volume changed", || {
        a.state.lock().peak < p * 0.6 && b.state.lock().peak < q * 0.6
    })
    .await;
    rt.group_transport(&g.id, Cmd::Seek(1.25)).await.unwrap();
    assert_eq!(
        (a.state.lock().media_frame, b.state.lock().media_frame),
        (60000, 60000)
    );
    rt.group_transport(&g.id, Cmd::Next).await.unwrap();
    until("both switched files", || {
        a.state.lock().mixed_sign == -first && b.state.lock().mixed_sign == -first
    })
    .await;
    rt.group_transport(&g.id, Cmd::Pause).await.unwrap();
    let n = a.state.lock().arms;
    rt.group_transport(&g.id, Cmd::Seek(2.)).await.unwrap();
    assert_eq!(n, a.state.lock().arms);
    let st = rt.list_sync_groups_detailed().await;
    assert!(!st[0].playing && st[0].position_secs == 2.);
    rt.group_transport(&g.id, Cmd::Previous).await.unwrap();
    until("both previous", || {
        a.state.lock().mixed_sign == first && b.state.lock().mixed_sign == first
    })
    .await;
    rt.group_transport(&g.id, Cmd::Seek(3.55)).await.unwrap();
    until("group naturally advances together", || {
        a.state.lock().mixed_sign == -first && b.state.lock().mixed_sign == -first
    })
    .await;
    rt.group_transport(&g.id, Cmd::Seek(3.65)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let st = rt.list_sync_groups_detailed().await;
            if !st[0].playing && st[0].error.is_none() && st[0].position_secs >= 3.99 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("both receivers finished and final queue stopped");
    assert!(a.state.lock().arm.is_none() && b.state.lock().arm.is_none());
    eprintln!(
        "both receivers: initial peaks {p:.4} / {q:.4}; seek acknowledgements 60000 / 60000; opposite PCM sign after next; both queues drained and cancelled"
    );
    b.state.lock().reject_cancel = true;
    assert!(
        rt.dissolve_sync_group(&g.id).await.is_err(),
        "receiver refusal must not be acknowledged as a successful group release"
    );
    assert!(!rt.list_sync_groups_detailed().await.is_empty());
    b.state.lock().reject_cancel = false;
    b.state.lock().stale_cancel_ack = true;
    assert!(
        rt.dissolve_sync_group(&g.id).await.is_err(),
        "ok with still-running receiver facts is not a stop"
    );
    b.state.lock().stale_cancel_ack = false;

    rt.group_transport(&g.id, Cmd::Pause).await.unwrap();
    rt.group_transport(&g.id, Cmd::Seek(1.75)).await.unwrap();
    let qid = rt.list_sync_groups_detailed().await[0]
        .queue_id
        .clone()
        .unwrap();
    let counts = (
        a.state.lock().lifetime_frames,
        b.state.lock().lifetime_frames,
    );
    assert!(
        !std::fs::read_to_string(rt.app().paths().data_dir.join("audio-sync-groups.json"))
            .unwrap()
            .contains("filePath")
    );
    rt.shutdown_async().await.unwrap();
    drop(rt);
    let cold = TwilightRuntime::new(cfg).unwrap();
    let recovered = cold.list_sync_groups_detailed().await;
    let card = &recovered[0];
    assert_eq!(card.id, g.id);
    assert_eq!(
        twilight_db::queue::get_queue_snapshot(cold.app().db(), &qid)
            .unwrap()
            .index,
        1
    );
    assert_eq!(card.queue_id.as_deref(), Some(qid.as_str()));
    assert_eq!(card.queue_total, 2);
    assert_eq!(card.queue_index, Some(1));
    assert_eq!(card.position_secs, 1.75);
    assert!((card.volume - 0.25).abs() < 0.001);
    assert!(!card.playing && card.members.iter().all(|m| !m.connected));
    assert_eq!(
        counts,
        (
            a.state.lock().lifetime_frames,
            b.state.lock().lifetime_frames
        )
    );
    cold.dissolve_sync_group(&g.id).await.unwrap();
    assert!(cold.list_sync_groups_detailed().await.is_empty());
    eprintln!(
        "cold restart restored the same independent SQLite group queue, index 1, 1.75 s, volume 25%, offline + paused; no new frames"
    );
    cold.shutdown_async().await.unwrap();
    sa.shutdown().await;
    sb.shutdown().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn large_zone_queue_is_complete_while_the_wall_only_reads_its_preview() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("none"));
    let rt = TwilightRuntime::new(cfg).unwrap();
    let items: Vec<_> = (0..270)
        .map(|i| TrackInput {
            id: format!("catalog-{i:04}"),
            file_key: format!("f:{i}"),
            title: format!("全集 {i:04}"),
            file_path: root.join(format!("{i}.wav")).to_string_lossy().into(),
            cover_ref: Some("cover://fixture.png".into()),
            source: "local".into(),
            duration: 4.,
            ..Default::default()
        })
        .collect();
    upsert_tracks(rt.app().db(), &items).unwrap();
    let a = rt.create_zone("书房", None).await.unwrap().zone_id;
    let b = rt.create_zone("客厅", None).await.unwrap().zone_id;
    assert_eq!(
        rt.zone_load_queue_from_query(&a, "全集").await.unwrap(),
        270
    );
    assert_eq!(
        rt.zone_queue_page(&a, 255, 15).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        15
    );
    let g = rt
        .create_sync_group(twilight_core::hub::SyncGroupCreateRequest {
            name: "全集".into(),
            source_zone_id: a.clone(),
            members: [a.clone(), b]
                .into_iter()
                .map(|zone_id| twilight_core::hub::SyncGroupCreateMember {
                    zone_id,
                    downstream_delay_ms: 0.,
                })
                .collect(),
        })
        .await
        .unwrap();
    assert_eq!(
        g.current_track
            .as_ref()
            .and_then(|t| t.cover_ref.as_deref()),
        Some("cover://fixture.png")
    );
    assert_eq!(g.queue_items.len(), 270);
    assert_eq!(rt.list_sync_groups_for_wall().await[0].queue_items.len(), 6);
    assert_eq!(
        rt.list_zones_for_wall()
            .await
            .zones
            .iter()
            .find(|z| z.id == a)
            .unwrap()
            .queue_items
            .len(),
        6
    );
    // Fail only the private profile's staged metadata replacement. Do not publish the new queue ID.
    let broken = rt.app().paths().data_dir.join("zones-sessions.json.tmp");
    std::fs::create_dir(&broken).unwrap();
    assert!(
        rt.group_load_queue_from_query(&g.id, "全集 0001")
            .await
            .is_err()
    );
    assert_eq!(rt.list_sync_groups_detailed().await[0].queue_id, g.queue_id);
    std::fs::remove_dir(broken).unwrap();
    assert_eq!(
        rt.group_load_queue_from_query(&g.id, "全集").await.unwrap(),
        270
    );
    let g2 = rt.list_sync_groups_detailed().await.remove(0);
    assert_ne!(g2.queue_id, g.queue_id);
    assert_eq!(g2.queue_total, 270);
    rt.dissolve_sync_group(&g.id).await.unwrap();
    rt.shutdown_async().await.unwrap();
}
