//! Independent Core checks for actual receiver EOF and exact-occurrence queue changes.
use serde_json::json;
use std::{fs, path::PathBuf, sync::Arc};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use twilight_core::{
    PlaybackOrderMode as Mode, PlaybackTransportState as T, TwilightRuntime, TwilightRuntimeConfig,
    tae,
    twilight_bridge::{CastDeviceInfo, CastProtocol, RemoteHttpServerConfig, RemoteServerMode},
    twilight_db::queue::QueueInsertItem,
};
type R<T> = Result<T, Box<dyn std::error::Error>>;
async fn control(port: u16, route: &str) -> R<()> {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
    s.write_all(
        format!("GET /qa/{route} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
    .await?;
    let mut body = String::new();
    s.read_to_string(&mut body).await?;
    assert!(body.starts_with("HTTP/1.1 200"));
    Ok(())
}
async fn wait(rt: &TwilightRuntime, index: i64, transport: T, p: f64) -> R<()> {
    for _ in 0..160 {
        let s = rt.app().playback().snapshot();
        if s.window.as_ref().unwrap().queue.index == index
            && s.clock.state == transport
            && (s.clock.position - p).abs() < 0.2
        {
            return Ok(());
        };
        tokio::time::sleep(std::time::Duration::from_millis(35)).await;
    }
    Err(format!(
        "expected {index} {transport:?} {p}: {:?} / {:?}",
        rt.app().playback().snapshot().clock,
        rt.cast_transport_error()
    )
    .into())
}
#[tokio::main]
async fn main() -> R<()> {
    let out = PathBuf::from(std::env::args_os().nth(1).unwrap());
    let media = PathBuf::from(std::env::var_os("TWILIGHT_GPUI_CAST_TRACKS").unwrap());
    let soap = std::env::var("TWILIGHT_GPUI_CAST_RECEIVER")?;
    let port = soap
        .strip_prefix("http://127.0.0.1:")
        .and_then(|s| s.split('/').next())
        .ok_or("loopback")?
        .parse()?;
    let mut cfg =
        TwilightRuntimeConfig::isolated(out.join("profile"), Some(Arc::new(tae::Engine::new()?)));
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(out.join("absent"));
    let rt = TwilightRuntime::new(cfg)?;
    let b = rt.app().playback();
    let task=async{let native=b.native().unwrap();let conf=tae::OutputConfig{output:tae::OutputBackend::from_wire("bridge-pcm"),device_id:"48000/2".into(),..Default::default()};native.engine.set_output_backend(&conf.output)?;native.engine.set_output_device(&conf.device_id)?;native.engine.set_output_config(&conf)?;b.apply_output_config(conf)?;rt.app().update_settings(|s|s.library_folders=vec![media.to_string_lossy().into()])?;
rt.start_remote_server(RemoteHttpServerConfig{bind_addr:"127.0.0.1:0".parse()?,mode:RemoteServerMode::Full,server_name:"Cast QA".into(),tls:None,trust_store_path:None,static_root:None,initial_pin:Some("315162".into())}).await?;
let dev=CastDeviceInfo{usn:"uuid:cast-test".into(),friendly_name:"Loopback".into(),manufacturer:"QA".into(),model_name:"QA".into(),location:soap.clone(),av_transport_url:Some(soap),rendering_control_url:None,last_seen_at_ms:0,protocol:CastProtocol::Dlna,host:None,port:None};
let tracks=[1,2,1].map(|n|QueueInsertItem{track_id:format!("song-{n}"),snapshot_json:Some(json!({"id":format!("song-{n}"),"source":"local","title":"同名录音","duration":60,"filePath":media.join(format!("{n}.wav"))}).to_string())});let start=b.load_tracks(&tracks,0,Mode::Sequential,"library",false)?;let first=start.window.unwrap().current.unwrap().entry_id;
rt.cast_occurrence_to_device(dev,&first).await?;wait(&rt,0,T::Playing,0.).await?;control(port,"position-12").await?;wait(&rt,0,T::Playing,12.).await?;
b.pause()?;wait(&rt,0,T::Paused,12.).await?;b.seek(9.)?;wait(&rt,0,T::Paused,9.).await?;b.play()?;wait(&rt,0,T::Playing,9.).await?;
b.jump_to_queue_index(2,None,true)?;wait(&rt,2,T::Playing,0.).await?;let end=b.snapshot().window.unwrap().current.unwrap().entry_id;assert_ne!(first,end);
control(port,"finish").await?;wait(&rt,2,T::Idle,0.).await?;tokio::time::sleep(std::time::Duration::from_millis(1200)).await;wait(&rt,2,T::Idle,0.).await?;assert!(b.is_managed_cast());
rt.disconnect_cast().await?;assert_eq!(b.snapshot().clock.state,T::Paused);assert_eq!(native.engine.playback_info()?.state,tae::types::PlaybackState::Stopped);assert!(rt.remote_listener_snapshot().await.unwrap().full_control);
fs::write(out.join("transport.json"),serde_json::to_vec_pretty(&json!({"receivedTime":12,"pausedSeek":9,"distinctOccurrence":first!=end,"lastTrackStoppedAtZeroOnce":true,"sleepAfterEofMs":1200,"localStopped":true,"fullServer":true}))?)?;
Ok::<(),Box<dyn std::error::Error>>(())}.await;
    rt.shutdown_async().await?;
    task
}
