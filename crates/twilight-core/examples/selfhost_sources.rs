//! Fixed Jellyfin and Navidrome packages against an explicitly supplied loopback test server.
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
macro_rules! ensure {
    ($cond:expr $(,)?) => { if !$cond { return Err(format!("check failed on line {}",line!()).into()); } };
    ($cond:expr,$($arg:tt)+) => { if !$cond { return Err(format!($($arg)+).into()); } };
}
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};
use twilight_core::{TwilightRuntime, TwilightRuntimeConfig, tae};
#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let out = PathBuf::from(args.next().unwrap());
    let bundled = PathBuf::from(args.next().unwrap());
    let source = std::env::var("TWILIGHT_SELFHOST_SOURCE")?;
    let phase = std::env::var("TWILIGHT_SELFHOST_PHASE")?;
    let origin = std::env::var("TWILIGHT_SELFHOST_SERVER")?;
    ensure!(origin.starts_with("http://127.0.0.1:"));
    let profile = out.join("profile");
    fs::create_dir_all(&out)?;
    let cfg = {
        let mut v = TwilightRuntimeConfig::isolated(profile, None);
        v.bundled_plugins_dir = Some(bundled);
        v.native_engine = Some(Arc::new(tae::Engine::new()?));
        v
    };
    let rt = TwilightRuntime::new(cfg)?;
    let id = format!("com.twilightecho.provider.{source}");
    let mgr = rt.plugin_manager();
    mgr.discover_plugins().await?;
    mgr.ensure_plugin_active(&id).await?;
    let native = rt.app().playback().native().unwrap();
    let output = tae::OutputConfig {
        output: tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    native.engine.set_output_backend(&output.output)?;
    native.engine.set_output_device(&output.device_id)?;
    native.engine.set_output_config(&output)?;
    rt.app().playback().apply_output_config(output)?;
    ensure!(native.engine.playback_info()?.output_info.actual_backend == "bridge-pcm");
    let call = |method: &'static str, args: Vec<Value>| {
        let id = id.clone();
        let source = source.clone();
        async move { mgr.invoke_provider(&id, &source, method, &args, None).await }
    };
    let status = call("checkLogin", vec![]).await?;
    let mut receipt = json!({"source":source,"phase":phase,"initial":status["loggedIn"]});
    if phase == "redirect-api" {
        ensure!(status["loggedIn"] == false);
        ensure!(call("searchSongs", vec!["灯塔夜航".into()]).await.is_err());
        receipt["foreignApiBlocked"] = true.into();
        fs::write(
            out.join("redirect-api.json"),
            serde_json::to_vec_pretty(&receipt)?,
        )?;
        rt.shutdown_async().await?;
        return Ok(());
    }
    if phase == "first" {
        ensure!(status["loggedIn"] == false);
        let user = std::env::var("TWILIGHT_SELFHOST_USER")?;
        let secret = std::env::var("TWILIGHT_SELFHOST_SECRET")?;
        ensure!(
            call(
                "loginWithServer",
                vec![json!(origin), json!(user), json!(secret)]
            )
            .await
            .is_err(),
            "ordinary plugin RPC cannot grant an origin"
        );
        receipt["unapprovedPluginRequestRejected"] = true.into();
        ensure!(
            Box::pin(mgr.login_with_server_account(
                &id,
                &source,
                &[json!(origin), json!(user), json!("invalid-test-secret")]
            ))
            .await
            .is_err()
        );
        ensure!(call("checkLogin", vec![]).await?["loggedIn"] == false);
        let secret = std::env::var("TWILIGHT_SELFHOST_SECRET")?;
        ensure!(
            Box::pin(mgr.login_with_server_account(
                &id,
                &source,
                &[json!(origin), json!(user), json!(secret)]
            ))
            .await?["loggedIn"]
                == true
        );
        receipt["badLoginRejected"] = true.into();
    } else if phase == "after-logout" {
        ensure!(status["loggedIn"] == false);
        ensure!(call("searchSongs", vec![json!("灯塔夜航")]).await.is_err());
        fs::write(
            out.join("after-logout.json"),
            serde_json::to_vec_pretty(&receipt)?,
        )?;
        rt.shutdown_async().await?;
        return Ok(());
    }
    ensure!(
        call("checkLogin", vec![]).await?["loggedIn"] == true,
        "account did not authenticate"
    );
    let results = call("searchSongs", vec![json!("灯塔夜航"), 2.into(), 0.into()]).await?;
    ensure!(results["items"].as_array().is_some_and(|a| a.len() == 2));
    let lib = call("fetchUserLibrary", vec![true.into()]).await?;
    ensure!(
        lib["playlists"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "night")
    );
    let descriptor = if source == "navidrome" {
        json!({"providerId":source,"method":"fetchPlaylistTracksPage","args":["night",0,200,false],"paging":{"offsetArg":1,"limitArg":2}})
    } else {
        json!({"providerId":source,"method":"fetchPlaylistTracks","args":["night",true]})
    };
    let stop = Arc::new(AtomicBool::new(false));
    let window = Box::pin(rt.open_provider_browse(descriptor, &stop)).await?;
    ensure!(
        window.total == 107,
        "expected 107 entries, got {}",
        window.total
    );
    let selected = &window.items[105];
    let expected = selected["id"].as_str().unwrap().to_string();
    ensure!(expected.ends_with("r106") && selected["artist"] == "林澄");
    let image = selected["cover"].as_str().unwrap_or("");
    ensure!(image.starts_with("twilight-media://image/native-selfhost-"));
    ensure!(rt.artwork().grant(image).is_some());
    let mut visible = false;
    for _ in 0..140 {
        if rt
            .artwork()
            .observe(image, twilight_core::ArtworkSize::Grid)
            .is_some()
        {
            visible = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    ensure!(visible, "private artwork did not decode");
    receipt["privateCoverDecoded"] = true.into();
    if source == "navidrome" {
        ensure!(
            call("fetchAlbumTracks", vec!["coast".into()])
                .await?
                .as_array()
                .unwrap()
                .len()
                == 107
        );
        ensure!(
            call(
                "fetchPlaylistTracksPage",
                vec!["night".into(), 100.into(), 7.into()]
            )
            .await?["tracks"]
                .as_array()
                .unwrap()
                .len()
                == 7
        );
    }
    let media = mgr
        .resolve_recording(&id, &source, selected, "standard", false)
        .await?;
    let twilight_core::twilight_plugins::mv_media::RecordingSource::Remote { media, .. } = media
    else {
        return Err("expected owned media".into());
    };
    if phase == "redirect-media" {
        ensure!(media.open().await.is_err());
        receipt["mediaRedirectBlocked"] = true.into();
        fs::write(
            out.join("redirect-media.json"),
            serde_json::to_vec_pretty(&receipt)?,
        )?;
        rt.shutdown_async().await?;
        return Ok(());
    }
    let reader = media.open().await?;
    let mut header = [0; 44];
    reader.read_at(0, &mut header).await?;
    ensure!(&header[..4] == b"RIFF");
    let playing = Box::pin(rt.play_browse_recording(
        window.scope.clone(),
        105,
        expected.clone(),
        json!({}),
        false,
        stop,
    ))
    .await?;
    ensure!(
        playing
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .is_some_and(|e| e.track_id == expected)
    );
    let mut n = 0;
    let mut power = 0f64;
    for _ in 0..150 {
        let p = native.engine.pull_bridge_audio(2048)?;
        if p.info.pcm.playing != 0 {
            ensure!(p.info.pcm.channels == 2 && p.info.pcm.sample_rate == 48000);
            n += p.bytes.len();
            power += p
                .bytes
                .chunks_exact(4)
                .map(|w| f32::from_le_bytes(w.try_into().unwrap()) as f64)
                .map(|f| f * f)
                .sum::<f64>();
            if power > 0. {
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    ensure!(
        n > 0 && power > 0.,
        "selected audio did not produce native PCM"
    );
    rt.app().playback().pause()?;
    receipt["members"] = window.total.into();
    receipt["selected"] = json!({"idSuffix":"r106","title":selected["title"],"artist":selected["artist"],"index":105});
    receipt["search"] = results["items"].as_array().unwrap().len().into();
    receipt["pcm"] =
        json!({"backend":"bridge-pcm","bytes":n,"channels":2,"rate":48000,"signal":true});
    if phase == "reopen" {
        call("logout", vec![]).await?;
        ensure!(call("checkLogin", vec![]).await?["loggedIn"] == false);
        ensure!(
            reader.read_at(0, &mut header).await.is_err(),
            "cached access survived logout"
        );
        ensure!(
            rt.artwork().grant(image).is_none()
                && rt
                    .artwork()
                    .observe(image, twilight_core::ArtworkSize::Grid)
                    .is_none(),
            "old artwork was still visible"
        );
        receipt["oldReaderRevoked"] = true.into();
        receipt["oldArtworkRevoked"] = true.into();
    }
    fs::write(
        out.join(format!("{phase}.json")),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    rt.shutdown_async().await?;
    Ok(())
}
