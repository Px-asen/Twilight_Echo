//! The account, queue, Cast lease, and HTTP media reader are production code.
//! Input comes from the companion script's two private loopback protocol fixtures only.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use twilight_core::{
    TwilightRuntime, TwilightRuntimeConfig, tae,
    twilight_bridge::{CastDeviceInfo, CastProtocol, RemoteHttpServerConfig, RemoteServerMode},
    twilight_plugins::{ProxyConfig, ProxyMode},
};
type R<T> = Result<T, Box<dyn std::error::Error>>;
async fn check(port: u16) -> R<Value> {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
    s.write_all(b"GET /qa/current HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await?;
    let mut buf = String::new();
    s.read_to_string(&mut buf).await?;
    Ok(serde_json::from_str(
        buf.lines()
            .find(|l| l.starts_with('{'))
            .ok_or("no loopback probe receipt")?,
    )?)
}
#[tokio::main]
async fn main() -> R<()> {
    let mut args = std::env::args_os().skip(1);
    let out = PathBuf::from(args.next().unwrap());
    let packages = PathBuf::from(args.next().unwrap());
    let kind = std::env::var("CAST_QA_SOURCE")?;
    let public = std::env::var("CAST_QA_ORIGIN")? == "public";
    let srv = std::env::var("CAST_QA_SERVER")?;
    let proxy = std::env::var("CAST_QA_PROXY")?;
    assert!(proxy.starts_with("http://127.0.0.1:"));
    assert!(if public {
        srv.starts_with("http://cast-upstream.example.invalid/")
    } else {
        srv.starts_with("http://127.0.0.1:")
    });
    let port: u16 = std::env::var("CAST_QA_RECEIVER")?.parse()?;
    fs::create_dir_all(&out)?;
    let mut cfg =
        TwilightRuntimeConfig::isolated(out.join("profile"), Some(Arc::new(tae::Engine::new()?)));
    cfg.bundled_plugins_dir = Some(packages);
    cfg.proxy = Some(ProxyConfig {
        mode: ProxyMode::Custom,
        custom_url: Some(proxy),
        no_proxy: Some("127.0.0.1,localhost".into()),
        auto_probe_local_ports: false,
        ..Default::default()
    });
    let rt = TwilightRuntime::new(cfg)?;
    let task=async{
 let native=rt.app().playback().native().unwrap();let output=tae::OutputConfig{output:tae::OutputBackend::from_wire("bridge-pcm"),device_id:"48000/2".into(),..Default::default()};native.engine.set_output_backend(&output.output)?;native.engine.set_output_device(&output.device_id)?;native.engine.set_output_config(&output)?;rt.app().playback().apply_output_config(output)?;
 let mgr=rt.plugin_manager();let pkg=format!("com.twilightecho.provider.{kind}");mgr.discover_plugins().await?;mgr.ensure_plugin_active(&pkg).await?;let auth=mgr.login_with_server_account(&pkg,&kind,&[srv.into(),std::env::var("CAST_QA_USER")?.into(),std::env::var("CAST_QA_SECRET")?.into()]).await?;assert_eq!(auth["loggedIn"],true);
 let _=rt.start_remote_server(RemoteHttpServerConfig{bind_addr:"127.0.0.1:0".parse()?,server_name:"Cast HTTP fixture".into(),mode:RemoteServerMode::Full,tls:None,trust_store_path:None,static_root:None,initial_pin:Some("567810".into())}).await?;
 let cancel=Arc::new(AtomicBool::new(false));let w=Box::pin(rt.open_provider_browse(json!({"providerId":kind,"method":"fetchPlaylistTracks","args":["night",false]}),&cancel)).await?;let id=w.items[105]["id"].as_str().unwrap().to_owned();assert!(id.ends_with("r106"));let state=Box::pin(rt.play_browse_recording(w.scope,105,id,json!({}),false,cancel)).await?;let e=state.window.unwrap().current.unwrap();let data:Value=serde_json::from_str(e.snapshot_json.as_deref().unwrap())?;assert!(data["nativeProviderAudio"].is_object()&&data.get("url").is_none()&&data.get("streamUrl").is_none()&&data.get("filePath").is_none());
 let soap=format!("http://127.0.0.1:{port}/avt");let dev=CastDeviceInfo{usn:"uuid:test-cast-qa".into(),friendly_name:"Fixture Receiver".into(),manufacturer:"QA".into(),model_name:"local".into(),location:soap.clone(),av_transport_url:Some(soap),rendering_control_url:None,last_seen_at_ms:0,protocol:CastProtocol::Dlna,host:None,port:None};
 let prev=check(port).await?["loads"].as_u64().unwrap();let res=Box::pin(rt.cast_occurrence_to_device(dev,&e.entry_id)).await;let now=check(port).await?;let mut report=json!({"source":kind,"public":public,"noUrlInNativeQueue":true,"occurrenceSelected":"r106"});
 if public{res?;assert_eq!(now["loads"],prev+1);assert_eq!(now["signature"],"RIFF");assert_eq!(now["status"],206);mgr.invoke_provider(&pkg,&kind,"logout",&[],None).await?;assert_eq!(check(port).await?["status"],403);rt.disconnect_cast().await?;assert_eq!(check(port).await?["status"],404);assert!(rt.remote_listener_snapshot().await.unwrap().full_control);report["range"]=206.into();report["afterLogout"]=403.into();report["afterStop"]=404.into();}
 else{assert!(res.is_err());assert_eq!(now["loads"],prev);assert_eq!(native.engine.playback_info()?.state,tae::types::PlaybackState::Stopped);
 assert!(matches!(rt.zones().active_zone(),twilight_core::ActiveAudioZone::Dlna{..}));
 rt.disconnect_cast().await?;
 assert!(matches!(rt.zones().active_zone(),twilight_core::ActiveAudioZone::Local));
 report["nativeStopped"]=true.into();report["unloadedTargetCleared"]=true.into();report["soapLoads"]=0.into();}
 fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&report)?)?;Ok::<(),Box<dyn std::error::Error>>(())
 }.await;
    rt.shutdown_async().await?;
    task
}
