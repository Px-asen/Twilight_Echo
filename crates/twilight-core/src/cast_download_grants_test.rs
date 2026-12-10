use super::*;
use crate::{TwilightRuntime, TwilightRuntimeConfig, hub::cast_media::paths::authorize};
use std::{fs, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
fn cfg(root: &Path, bundle: &Path) -> TwilightRuntimeConfig {
    let mut c = TwilightRuntimeConfig::isolated(root, None);
    c.bundled_plugins_dir = Some(bundle.into());
    c.auto_activate_bundled_providers = false;
    c
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cast_uses_canonical_audio_grants_and_only_successful_session_downloads() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let lib = root.join("music");
    let dl = root.join("downloads");
    let cache = root.join("music-cache");
    let bundle = root.join("bundled");
    let plug = bundle.join("fixture");
    let profile = root.join("profile");
    for p in [&lib, &dl, &cache, &plug] {
        fs::create_dir_all(p).unwrap();
    }
    let sock = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    let mut wav = b"RIFF".to_vec();
    let size = 48000u32 * 2;
    wav.extend((36 + size).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(48000u32.to_le_bytes());
    wav.extend(96000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(size.to_le_bytes());
    wav.resize(44 + size as usize, 0);
    let server = tokio::spawn(async move {
        let (mut s, _) = sock.accept().await.unwrap();
        let mut b = [0; 2048];
        let _ = s.read(&mut b).await;
        let h = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            wav.len()
        );
        s.write_all(h.as_bytes()).await.unwrap();
        s.write_all(&wav).await.unwrap();
    });
    fs::write(plug.join("plugin.json"),serde_json::json!({"id":"com.example.cast-download","version":"1.0.0","type":["provider"],"name":"Cast grant fixture","description":"Local fixture","author":"QA","license":"MIT","main":"index.mjs","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network","settings","library:read"]}).to_string()).unwrap();
    fs::write(plug.join("index.mjs"),format!(r#"export async function activate(c){{await c.twilight.providers.register({{id:'castdownload',name:'Local fixture',capabilities:['download'],createDownload:async r=>({{jobId:r.track.id,status:r.track.id.endsWith('bad')?'failed':r.track.id.endsWith('cancel')?'cancelled':'ready',fileName:'done.wav'}}),getDownload:async()=>({{status:'ready'}}),cancelDownload:async()=>true,getDownloadFile:async()=>({{url:'http://{addr}/result.wav',fileName:'done.wav'}})}})}}"#)).unwrap();
    let rt = TwilightRuntime::bootstrap(cfg(&profile, &bundle))
        .await
        .unwrap();
    rt.plugin_manager()
        .ensure_plugin_active("com.example.cast-download")
        .await
        .unwrap();
    let boot_root = rt.app().settings().default_cache_for_backup();
    let fresh_cache_audio = boot_root.join("ncm-cache/boot.flac");
    fs::write(&fresh_cache_audio, b"managed").unwrap();
    assert_eq!(
        authorize(&rt, &fresh_cache_audio.to_string_lossy()).unwrap(),
        fs::canonicalize(&fresh_cache_audio).unwrap()
    );
    let runtime_lib = lib.to_string_lossy().into_owned();
    let runtime_cache = cache.to_string_lossy().into_owned();
    let runtime_dl = dl.to_string_lossy().into_owned();
    rt.app()
        .update_settings(|s| {
            s.library_folders = vec![runtime_lib];
            s.music_cache_path = runtime_cache.clone();
            s.cache_path = runtime_cache;
            s.download_folder = runtime_dl
        })
        .unwrap();
    let check = |p: &Path| authorize(&rt, &p.to_string_lossy());
    let allowed = lib.join("收听.FLAC");
    fs::write(&allowed, b"owned").unwrap();
    assert_eq!(
        check(&allowed).unwrap(),
        fs::canonicalize(&allowed).unwrap()
    );
    let blocked = dl.join("else.wav");
    fs::write(&blocked, b"not granted").unwrap();
    assert!(check(&blocked).is_err());
    let text = lib.join("personal.txt");
    fs::write(&text, b"not audio").unwrap();
    assert!(check(&text).is_err());
    for k in [
        "renderer-cache",
        "audio-engine-cache",
        "network-cache",
        "ncm-cache",
        "cover-cache",
    ] {
        fs::create_dir(cache.join(k)).unwrap();
    }
    let cached = cache.join("ncm-cache/sample.flac");
    fs::write(&cached, b"cache").unwrap();
    assert!(check(&cached).is_ok());
    let outside = cache.join("arbitrary.flac");
    fs::write(&outside, b"outside").unwrap();
    assert!(check(&outside).is_err());
    fs::remove_dir(cache.join("cover-cache")).unwrap();
    assert!(
        check(&cached).is_err(),
        "partial cache layout must not mint a grant"
    );
    let create = |kind: &str| {
        let v = serde_json::json!({"id":format!("castdownload:{kind}"),"title":kind,"artist":"QA","album":"fixture"});
        rt.downloads().create(
            "castdownload".into(),
            v,
            ProviderDownloadQuality::Lossless,
            None,
        )
    };
    let t = create("success").await.unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    let done = loop {
        assert!(std::time::Instant::now() < until, "download stalled");
        let s = rt.downloads().get(&t.id).unwrap();
        if s.status.is_terminal() {
            break s;
        };
        tokio::time::sleep(Duration::from_millis(40)).await;
    };
    assert_eq!(
        done.status,
        ProviderDownloadStatus::Completed,
        "{:?}",
        done.error
    );
    let output = done.target_path.clone().unwrap();
    let canonical = fs::canonicalize(&output).unwrap();
    assert_eq!(check(&output).unwrap(), canonical);
    assert_eq!(
        create("bad").await.unwrap().status,
        ProviderDownloadStatus::Failed
    );
    assert_eq!(
        create("cancel").await.unwrap().status,
        ProviderDownloadStatus::Cancelled
    );
    assert!(check(&blocked).is_err());
    // The archive UI only hides a row. Join the worker and use actual retention to drop
    // its backing record as well: neither is allowed to affect this session's grant.
    rt.downloads().shutdown().await;
    {
        let mut tasks = rt.downloads().tasks.write();
        for n in 0..TERMINAL_TASK_RETENTION {
            let mut retained = done.clone();
            retained.id = format!("retained-{n}");
            tasks.push(TaskEntry {
                task: retained,
                committing: false,
                cancel: Arc::new(AtomicBool::new(false)),
                handle: None,
            });
        }
        prune_terminal_tasks(&mut tasks);
    }
    assert!(
        rt.downloads().get(&t.id).is_err(),
        "production retention removes the completed task"
    );
    assert_eq!(
        check(&output).unwrap(),
        canonical,
        "removing task history cannot revoke a granted file"
    );
    server.await.unwrap();
    rt.shutdown_async().await.unwrap();
    drop(rt);
    let restarted = TwilightRuntime::bootstrap(cfg(&profile, &bundle))
        .await
        .unwrap();
    assert!(
        authorize(&restarted, &output.to_string_lossy()).is_err(),
        "completed file permission must not persist"
    );
    restarted.shutdown_async().await.unwrap();
}
