//! Controlled server for the unchanged Electron web remote: loopback + in-memory PCM only.
//! The stdio test controller is local to the launching test; it is not an HTTP endpoint.
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use twilight_core::{TwilightRuntime, TwilightRuntimeConfig, tae, twilight_db};
fn write_sample(path: &Path) -> std::io::Result<()> {
    let n = 48000u32 * 32 * 2;
    let mut out = b"RIFF".to_vec();
    out.extend((n + 36).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(48000u32.to_le_bytes());
    out.extend(96000u32.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(n.to_le_bytes());
    out.resize(44 + n as usize, 0);
    fs::write(path, out)
}
fn reply(v: Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{v}")?;
    out.flush()
}
async fn status(rt: &TwilightRuntime) -> Value {
    let listener = rt.remote_listener_snapshot().await;
    let e = rt.app().playback().native_playback_info().ok().flatten();
    json!({"running":listener.is_some(),"port":listener.as_ref().map(|s|s.address.port()),"pending":listener.as_ref().map(|s|&s.pending),"trusted":listener.as_ref().map(|s|&s.trusted),"clients":listener.as_ref().map(|s|s.clients),"fingerprint":listener.as_ref().and_then(|s|s.tls_fingerprint.as_ref()),"pin":listener.as_ref().map(|s|&s.pin),"urls":listener.as_ref().map(|s|&s.urls),"paired":listener.as_ref().is_some_and(|s|s.paired),"confirmed":rt.configured_desktop_remote(),"discovery":listener.as_ref().map(|s|&s.discovery_status),"engine":e.as_ref().map(|e|json!({"actual":e.output_info.actual_backend,"play":e.state,"source":std::path::Path::new(&e.source).file_name().and_then(|n|n.to_str()),"position":e.position,"volume":e.volume}))})
}
fn seed_repeat(rt: &TwilightRuntime, changed: bool) -> Result<(), Box<dyn std::error::Error>> {
    use twilight_db::personal::{PlaylistItemInput, upsert_playlist};
    let items: Vec<_> = ["studio-a", "studio-b", "studio-a"]
        .into_iter()
        .enumerate()
        .map(|(i, id)| PlaylistItemInput {
            entry_id: Some(format!("fixture-occurrence-{i}")),
            track_id: id.into(),
            source: "local".into(),
            file_path: String::new(),
            snapshot_json: None,
            added_at: 1,
        })
        .collect();
    upsert_playlist(
        rt.app().db(),
        "fixture-echoes",
        "Echo Occurrences",
        "manual",
        if changed { "Updated" } else { "" },
        None,
        false,
        None,
        None,
        &items,
    )?;
    Ok(())
}
#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    let profile = PathBuf::from(&args[1]);
    let original = PathBuf::from(&args[2]);
    let new = args[3] == "new";
    if new {
        fs::create_dir(&profile)?;
        fs::write(profile.join("remote-test-profile"), b"isolated-loopback")?
    } else if !profile.join("remote-test-profile").is_file() {
        return Err("expected isolated fixture profile".into());
    }
    let mut cfg = TwilightRuntimeConfig::isolated(&profile, None);
    assert!(cfg.desktop_remote_bind_ip.is_loopback());
    cfg.remote_static_root = Some(original);
    cfg.bundled_plugins_dir = Some(profile.join("empty-plugins"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg)?;
    if new {
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))?
            .local_addr()?
            .port();
        rt.app().update_settings(|s| {
            s.remote_control_port = port;
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
            s.watch_library = false;
        })?;
        fs::create_dir_all(&rt.app().paths().cover_cache_dir)?;
        image::RgbImage::from_pixel(8, 8, image::Rgb([51, 119, 155]))
            .save(rt.app().paths().cover_cache_dir.join("remote-fixture.png"))?;
        let mut tracks = vec![];
        for (i, id) in ["studio-a", "studio-b", "studio-c"].into_iter().enumerate() {
            let path = profile.join(format!("{id}.wav"));
            write_sample(&path)?;
            tracks.push(twilight_db::library::TrackInput {
                id: id.into(),
                file_key: id.into(),
                file_path: path.to_string_lossy().into(),
                title: format!("Studio {}", i + 1),
                cover_ref: Some("cover://remote-fixture.png".into()),
                artist: "Night Room".into(),
                album: "Studio Tapes".into(),
                duration: 32.,
                sample_rate: Some(48000),
                bits_per_sample: Some(16),
                channels: Some(1),
                source: "local".into(),
                is_lossless: true,
                ..Default::default()
            });
        }
        twilight_db::library::upsert_tracks(rt.app().db(), &tracks)?;
        let rows: Vec<_> = tracks
            .iter()
            .map(|s| {
                twilight_db::library::get_track_by_id(rt.app().db(), &s.id)
                    .unwrap()
                    .unwrap()
            })
            .collect();
        twilight_db::personal::append_tracks_to_manual_playlist(
            rt.app().db(),
            None,
            "Studio Set",
            &rows,
        )?;
    }
    if new {
        seed_repeat(&rt, false)?;
    }
    let engine = Arc::new(tae::Engine::new()?);
    rt.app().attach_native_engine(engine.clone())?;
    let bridge = tae::OutputConfig {
        output: tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    engine.set_output_backend(&bridge.output)?;
    engine.set_output_device(&bridge.device_id)?;
    let ack = rt.app().playback().apply_output_config(bridge)?;
    assert_eq!(ack.committed_config.output.as_str(), "bridge-pcm");
    assert_eq!(
        engine.playback_info()?.output_info.actual_backend,
        "bridge-pcm"
    );
    if new {
        rt.set_desktop_remote_enabled(true).await?;
    } else {
        rt.restore_configured_remote().await;
    }
    let (quit, mut stop) = tokio::sync::watch::channel(false);
    let worker = rt.clone();
    let audio = engine.clone();
    let pump = tokio::spawn(async move {
        let mut int = tokio::time::interval(Duration::from_millis(40));
        let mut i = 0;
        loop {
            tokio::select! {_=int.tick()=>{i+=1; if let Ok(info)=audio.playback_info(){assert_eq!(info.output_info.actual_backend,"bridge-pcm");if info.state==tae::PlaybackState::Playing{let _samples=audio.pull_bridge_audio(1920).expect("Bridge PCM");}}if i%18==0{let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;let _=worker.app().playback().tick(now);worker.refresh_remote_snapshot().await;}},_=stop.changed()=>break}
        }
    });
    reply(status(&rt).await)?;
    for l in io::stdin().lock().lines() {
        let l = l?;
        let cmd = l.trim();
        match cmd {
            "quit" => break,
            "enable" => rt.set_desktop_remote_enabled(true).await?,
            "disable" => rt.set_desktop_remote_enabled(false).await?,
            "rotate" => {
                rt.rotate_remote_pin().await?;
            }
            "local-next" => {
                rt.app().playback().next(true)?;
            }
            "deep-queue" => {
                let mut items = (0..1203)
                    .map(|_| twilight_db::queue::QueueInsertItem {
                        track_id: "studio-a".into(),
                        snapshot_json: None,
                    })
                    .collect::<Vec<_>>();
                items[1202].track_id = "studio-c".into();
                rt.app().playback().load_tracks(
                    &items,
                    0,
                    twilight_core::PlaybackOrderMode::Sequential,
                    "fixture",
                    false,
                )?;
                rt.refresh_remote_snapshot().await;
            }
            "edit-repeat" => seed_repeat(&rt, true)?,
            "approve" | "reject" => {
                let snap = rt.remote_listener_snapshot().await.unwrap();
                let id = &snap.pending.first().ok_or("no pending request")?.id;
                assert!(rt.decide_remote_pairing(id, cmd == "approve").await);
            }
            "revoke-device" => {
                let snap = rt.remote_listener_snapshot().await.unwrap();
                let id = &snap.trusted.first().ok_or("no trusted device")?.id;
                rt.revoke_remote_device(id).await?;
            }
            "status" => {}
            _ => return Err("unknown local fixture instruction".into()),
        };
        reply(status(&rt).await)?;
    }
    let _ = quit.send(true);
    pump.await?;
    rt.shutdown_async().await?;
    Ok(())
}
