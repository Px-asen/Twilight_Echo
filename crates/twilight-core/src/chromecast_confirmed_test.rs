use super::*;
#[path = "../../twilight-bridge/tests/support/chromecast_peer.rs"]
mod receiver;
use receiver::{Peer, Response};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use twilight_bridge::{CastDeviceInfo, CastProtocol, RemoteHttpServerConfig, RemoteServerMode};
use twilight_db::{
    library::{TrackInput, upsert_tracks},
    queue::QueueInsertItem,
};

async fn status(uri: &str) -> Option<u16> {
    let u = url::Url::parse(uri).unwrap();
    assert_eq!(u.host_str(), Some("127.0.0.1"));
    let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", u.port().unwrap()))
        .await
        .ok()?;
    socket.write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=0-3\r\nConnection: close\r\n\r\n",u.path()).as_bytes()).await.unwrap();
    let mut b = vec![0; 512];
    let n = socket.read(&mut b).await.unwrap();
    std::str::from_utf8(&b[..n])
        .ok()?
        .lines()
        .next()?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}
async fn setup(peer: &Peer) -> (tempfile::TempDir, Arc<TwilightRuntime>, CastDeviceInfo) {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = crate::TwilightRuntimeConfig::isolated(tmp.path(), None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(tmp.path().join("none"));
    cfg.desktop_remote_bind_ip = "127.0.0.1".parse().unwrap();
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.app()
        .update_settings(|s| s.library_folders = vec![tmp.path().to_string_lossy().to_string()])
        .unwrap();
    let mut tracks = vec![];
    for (i, id) in ["left", "right"].iter().enumerate() {
        let f = tmp.path().join(format!("{id}.wav"));
        let mut b = vec![0u8; 1644];
        b[0..4].copy_from_slice(b"RIFF");
        b[4..8].copy_from_slice(&1636u32.to_le_bytes());
        b[8..16].copy_from_slice(b"WAVEfmt ");
        b[16..20].copy_from_slice(&16u32.to_le_bytes());
        b[20..24].copy_from_slice(&[1, 0, 1, 0]);
        b[24..28].copy_from_slice(&8000u32.to_le_bytes());
        b[28..32].copy_from_slice(&16000u32.to_le_bytes());
        b[32..36].copy_from_slice(&[2, 0, 16, 0]);
        b[36..40].copy_from_slice(b"data");
        b[40..44].copy_from_slice(&1600u32.to_le_bytes());
        b[44] = i as u8;
        std::fs::write(&f, b).unwrap();
        tracks.push(TrackInput {
            id: id.to_string(),
            title: "same title".into(),
            artist: "fixture".into(),
            codec: "WAV".into(),
            file_path: f.to_string_lossy().into(),
            source: "local".into(),
            duration: 60.,
            ..Default::default()
        });
    }
    upsert_tracks(rt.app().db(), &tracks).unwrap();
    rt.app()
        .playback()
        .load_tracks(
            &tracks
                .iter()
                .map(|t| QueueInsertItem {
                    track_id: t.id.clone(),
                    snapshot_json: None,
                })
                .collect::<Vec<_>>(),
            0,
            crate::PlaybackOrderMode::ListLoop,
            "library",
            false,
        )
        .unwrap();
    rt.start_remote_server(RemoteHttpServerConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        server_name: "private fixture".into(),
        mode: RemoteServerMode::MediaOnly,
        tls: None,
        trust_store_path: None,
        static_root: None,
        initial_pin: None,
    })
    .await
    .unwrap();
    let device = CastDeviceInfo {
        usn: "local-chrome".into(),
        friendly_name: "private receiver".into(),
        location: "".into(),
        manufacturer: "fixture".into(),
        model_name: "Cast v2".into(),
        av_transport_url: None,
        rendering_control_url: None,
        last_seen_at_ms: 0,
        protocol: CastProtocol::Chromecast,
        host: Some("127.0.0.1".into()),
        port: Some(peer.port),
    };
    (tmp, rt, device)
}
fn cursor(rt: &TwilightRuntime) -> (String, i64, String) {
    let w = rt.app().playback().snapshot().window.unwrap();
    (w.queue.id, w.queue.revision, w.current.unwrap().entry_id)
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn chromecast_denied_load_does_not_confirm_selection_or_consume_queue() {
    let peer = Peer::start().await;
    let (_tmp, rt, dev) = setup(&peer).await;
    let before = cursor(&rt);
    peer.reply("LOAD", Response::Error("LOAD_FAILED"));
    let err = rt
        .cast_occurrence_to_device(dev.clone(), &before.2)
        .await
        .expect_err("a rejected LOAD was reported as a successful cast");
    assert!(err.to_string().contains("LOAD_FAILED"));
    assert_eq!(cursor(&rt), before);
    assert!(!rt.zones.cast_lease.lock().as_ref().is_some_and(|l| l.ready));
    rt.disconnect_cast().await.unwrap();
    rt.shutdown_async().await.unwrap();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn chromecast_active_lease_and_cursor_only_advance_after_receiver_ack() {
    let peer = Peer::start().await;
    let (_tmp, rt, dev) = setup(&peer).await;
    let a = cursor(&rt);
    rt.cast_occurrence_to_device(dev, &a.2).await.unwrap();
    let old = peer.uri();
    assert_eq!(status(&old).await, Some(206));
    peer.reply("PAUSE", Response::Error("INVALID_REQUEST"));
    peer.reply("STOP", Response::Error("INVALID_REQUEST"));
    assert!(rt.cast_command_async(Command::Pause).await.is_err());
    assert_eq!(cursor(&rt), a);
    assert_eq!(status(&old).await, Some(206));
    assert!(
        rt.zones
            .cast_lease
            .lock()
            .as_ref()
            .is_some_and(|l| !l.stop_acknowledged)
    );
    rt.cast_command_async(Command::Seek(1.)).await.unwrap();
    rt.cast_command_async(Command::Pause).await.unwrap();
    peer.reply("STOP", Response::Error("INVALID_REQUEST"));
    assert!(rt.cast_command_async(Command::Next(true)).await.is_err());
    assert_eq!(
        cursor(&rt),
        a,
        "unacknowledged STOP changed the queue cursor"
    );
    assert_eq!(
        status(&old).await,
        Some(206),
        "receiver is still entitled to read its media"
    );
    peer.reply("LOAD", Response::Error("LOAD_CANCELLED"));
    assert!(rt.cast_command_async(Command::Next(true)).await.is_err());
    assert_eq!(
        cursor(&rt),
        a,
        "failed next selected an unaccepted occurrence"
    );
    rt.cast_command_async(Command::Next(true)).await.unwrap();
    let b = cursor(&rt);
    assert_eq!(a.0, b.0);
    assert_ne!(a.2, b.2);
    let new = peer.uri();
    assert_ne!(new, old);
    assert_eq!(status(&new).await, Some(206));
    let retired = status(&old).await;
    assert_ne!(retired, Some(206));
    peer.reply("STOP", Response::Error("INVALID_REQUEST"));
    assert!(rt.disconnect_cast().await.is_err());
    assert_eq!(status(&new).await, Some(206));
    rt.disconnect_cast().await.unwrap();
    assert_ne!(status(&new).await, Some(206));
    println!(
        "Receiver-confirmed queue: {} -> {}; occurrence {} -> {}; retired range status {:?}; final STOP acknowledged",
        a.1, b.1, a.2, b.2, retired
    );
    rt.shutdown_async().await.unwrap();
}
