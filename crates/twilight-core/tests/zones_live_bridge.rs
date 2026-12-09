use std::time::Duration;
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig,
    hub::{SyncGroupCreateMember, SyncGroupCreateRequest, ZoneTransportCommand},
};
use twilight_db::library::{TrackInput, upsert_tracks};
#[path = "support/zone_receiver.rs"]
mod fixture;
use fixture::*;
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn loopback_members_ack_or_cancel_without_fictional_sync() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut cfg = TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("none"));
    let rt = TwilightRuntime::new(cfg).unwrap();
    let wav = root.join("Silent loopback.wav");
    silence(&wav);
    upsert_tracks(
        rt.app().db(),
        &[TrackInput {
            id: "bridge-track".into(),
            file_key: "f:bridge".into(),
            title: "Silent loopback".into(),
            artist: "Fixture".into(),
            file_path: wav.to_string_lossy().into(),
            duration: 4.,
            sample_rate: Some(48000),
            bits_per_sample: Some(16),
            channels: Some(2),
            codec: "WAV".into(),
            source: "local".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    let a = MemoryReceiver::new(true);
    let b = MemoryReceiver::new(true);
    let unavailable = MemoryReceiver::new(false);
    let mut sa = server(root, "a", a.clone()).await;
    let mut sb = server(root, "b", b.clone()).await;
    let mut sc = server(root, "c", unavailable.clone()).await;
    let za = rt
        .create_zone("书房", Some(&sa.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap();
    assert!(za.connect_error.is_none());
    let zb = rt
        .create_zone("客厅", Some(&sb.uri_for_host("127.0.0.1").to_uri_string()))
        .await
        .unwrap();
    assert!(zb.connect_error.is_none());
    let zc = rt
        .create_zone(
            "只支持普通播放",
            Some(&sc.uri_for_host("127.0.0.1").to_uri_string()),
        )
        .await
        .unwrap();
    assert!(
        !rt.list_zones()
            .await
            .zones
            .iter()
            .find(|z| z.id == zc.zone_id)
            .unwrap()
            .adaptive_supported
    );
    rt.zone_load_queue_from_query(&za.zone_id, "Silent loopback")
        .await
        .unwrap();
    let request = SyncGroupCreateRequest {
        name: "双房".into(),
        source_zone_id: za.zone_id.clone(),
        members: vec![
            SyncGroupCreateMember {
                zone_id: za.zone_id.clone(),
                downstream_delay_ms: 0.,
            },
            SyncGroupCreateMember {
                zone_id: zb.zone_id.clone(),
                downstream_delay_ms: 8.,
            },
        ],
    };
    let group = rt.create_sync_group(request.clone()).await.unwrap();
    assert!(
        group
            .members
            .iter()
            .all(|member| member.dsp_delay_ms.is_none())
    );
    b.state.lock().reject_arm = true;
    assert!(
        rt.group_transport(&group.id, ZoneTransportCommand::Play)
            .await
            .is_err()
    );
    assert!(
        a.state.lock().cancels > 0 && b.state.lock().cancels > 0,
        "all prepared receivers must cancel"
    );
    assert!(a.state.lock().arm.is_none());
    b.state.lock().reject_arm = false;
    rt.group_transport(&group.id, ZoneTransportCommand::Play)
        .await
        .unwrap();
    assert!(a.state.lock().received >= 1024 && b.state.lock().received >= 1024);
    assert!(a.state.lock().arms > 0 && b.state.lock().arms > 0);
    rt.group_transport(&group.id, ZoneTransportCommand::Pause)
        .await
        .unwrap();
    assert!(a.state.lock().arm.is_none() && b.state.lock().arm.is_none());
    rt.group_transport(&group.id, ZoneTransportCommand::Play)
        .await
        .unwrap();
    let before = a.state.lock().cancels;
    sb.shutdown().await;
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            if !rt.list_sync_groups_detailed().await[0].playing && a.state.lock().cancels > before {
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("surviving receiver did not silence after disconnect");
    let status = &rt.list_sync_groups_detailed().await[0];
    assert!(status.error.is_some());
    assert!(a.state.lock().arm.is_none());
    assert!(
        rt.dissolve_sync_group(&group.id).await.is_err(),
        "unacknowledged offline group must not report successful release"
    );
    let mut replacement = server(root, "replacement", b.clone()).await;
    rt.connect_zone(
        &zb.zone_id,
        &replacement.uri_for_host("127.0.0.1").to_uri_string(),
    )
    .await
    .unwrap();
    let healed = rt.list_sync_groups_detailed().await;
    assert!(!healed[0].playing && healed[0].error.is_none());
    rt.dissolve_sync_group(&group.id).await.unwrap();
    assert!(rt.list_sync_groups_detailed().await.is_empty());
    let registry = rt.list_zones().await;
    let original = registry.zones.iter().find(|z| z.id == za.zone_id).unwrap();
    assert_eq!(original.queue_total, 1);
    assert!(original.group_id.is_none());
    let (af, aa, ac) = {
        let v = a.state.lock();
        (v.received, v.arms, v.cancels)
    };
    let (bf, ba, bc) = {
        let v = b.state.lock();
        (v.received, v.arms, v.cancels)
    };
    eprintln!(
        "TLS/PCM: study={} frames, {} arms, {} cancels; living={} frames, {} arms, {} cancels; reconnect joined and group released, source queue={}",
        af, aa, ac, bf, ba, bc, original.queue_total
    );
    let restarted = rt.create_sync_group(request).await.unwrap();
    rt.group_transport(&restarted.id, ZoneTransportCommand::Play)
        .await
        .unwrap();
    let before_exit = (a.state.lock().cancels, b.state.lock().cancels);
    rt.shutdown_async().await.unwrap();
    assert!(
        a.state.lock().cancels > before_exit.0 && b.state.lock().cancels > before_exit.1,
        "shutdown must cancel each receiver before closing its socket"
    );
    replacement.shutdown().await;
    sa.shutdown().await;
    sc.shutdown().await;
}
