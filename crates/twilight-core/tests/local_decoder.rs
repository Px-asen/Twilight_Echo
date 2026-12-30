use serde_json::json;
use std::{fs, time::Duration};
use twilight_core::{ScanMode, TwilightRuntime, TwilightRuntimeConfig, tae::InputProvider};
use twilight_plugins::runtime::manager::PluginIsolationMode;

const ID: &str = "com.example.decoder";
const PLUGIN: &str = r#"
module.exports = {
  async activate({twilight: t}) {
    globalThis.closed = 0;
    const paths = new Map();
    for (const id of ['wrong-header', 'fallback']) {
      await t.decoders.register({ id, extensions: ['.demo'],
        probe() { throw Error("wrong decoder"); }, open(){}, readAt(){}, close(){} });
    }
    await t.decoders.register({
      id: "demo", name: "Demo", extensions: [".demo"], magic: ["TEST"], priority: 10,
      async probe(path) {
        const prefix = await t.files.readRange(path, 0, 4);
        if (!(prefix instanceof Uint8Array) || prefix[0] !== 84) throw Error("bad prefix");
        if (path.includes("broken")) throw Error("demo probe failure");
        return {format:"WAV", metadata:{title:"Example", artist:"Artist", album:"Album",
          durationMs:1250, sampleRate:96000, bitDepth:24, channels:2},
          cover:{mime:"image/png",data:[137,80,78,71]}};
      },
      async open(path) {
        paths.set(0,path);
        return {handleId:0,size:(await t.files.stat(path)).size-4};
      },
      async readAt(id,offset,length) {
        const bytes = await t.files.readRange(paths.get(id), offset+4, length);
        return Buffer.from(bytes).toString("base64");
      },
      close(id) { paths.delete(id); globalThis.closed++; }
    });
  }
};
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn local_decoder_scan_stream_and_revoke() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let plugin = root.join("plugins/demo");
    let music = root.join("music");
    fs::create_dir_all(&plugin).unwrap();
    fs::create_dir_all(&music).unwrap();
    let path = music.join("track.DEMO");
    fs::write(&path, b"TESTabcdefghij").unwrap();
    fs::write(music.join("broken.demo"), b"TESTbad").unwrap();
    fs::write(
        plugin.join("plugin.json"),
        json!({
            "id":ID, "name":"Demo", "description":"Local decoder", "version":"1.0.0",
            "license":"MIT", "author":"Test", "apiVersion":4, "type":["decoder"],
            "main":"index.js", "engines":{"twilightEcho":">=0.20.0"},
            "permissions":["filesystem:read"], "contributes":{"decoders":[
                {"id":"wrong-header","extensions":[".demo"],"magic":["OTHER"],"priority":20},
                {"id":"demo","extensions":[".demo"],"magic":["TEST"],"priority":10},
                {"id":"fallback","extensions":[".demo"],"priority":0}
            ]}
        })
        .to_string(),
    )
    .unwrap();
    fs::write(plugin.join("index.js"), PLUGIN).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(root.join("rt"), None);
    cfg.plugins_dir = Some(root.join("plugins"));
    cfg.bundled_plugins_dir = Some(root.join("empty"));
    let rt = TwilightRuntime::new(cfg).unwrap();
    let manager = rt.plugin_manager();
    let mode = if std::env::var_os("TWILIGHT_PLUGIN_HOST_EXE").is_some() {
        PluginIsolationMode::StrictWorker
    } else {
        PluginIsolationMode::InProcess
    };
    manager.set_isolation_mode(mode);
    manager.discover_plugins().await.unwrap();
    manager.set_plugin_enabled(ID, true).await.unwrap();
    let app = rt.app();
    app.update_settings(|s| {
        s.watch_library = false;
        s.library_folders = vec![music.to_string_lossy().into_owned()];
    })
    .unwrap();
    assert!(app.scanner().is_supported_audio_path(&path));
    let scan = app.scan_configured_folders(ScanMode::Full).unwrap();
    assert_eq!(scan.tracks_upserted, 1, "{scan:?}");
    assert_eq!(scan.covers_cached, 1);
    assert_eq!(scan.errors.len(), 1);
    assert!(scan.errors[0].contains("demo probe failure"), "{scan:?}");
    let title: String =
        app.db()
            .read(|conn| {
                Ok(conn.query_row(
        "SELECT title FROM tracks WHERE artist='Artist' AND album='Album' AND duration=1.25
         AND sample_rate=96000 AND bits_per_sample=24 AND channels=2 AND codec='WAV'",
        [], |r|r.get(0))?)
            })
            .unwrap();
    assert_eq!(title, "Example");
    let provider = rt.network_input_provider();
    fs::write(root.join("outside.demo"), b"TESToutside").unwrap();
    assert!(
        provider
            .open(&root.join("outside.demo").to_string_lossy())
            .is_none()
    );
    assert!(
        provider
            .open(&music.join("native.wav").to_string_lossy())
            .is_none()
    );
    let stream = provider
        .open(&path.to_string_lossy())
        .expect("decoder stream");
    assert_eq!(stream.size(), 10);
    assert!(
        !manager
            .hibernate_idle_plugins(u64::MAX)
            .await
            .iter()
            .any(|p| p == ID)
    );
    let mut dst = [0u8; 4];
    assert_eq!(stream.read_at(8, &mut dst), 2);
    assert_eq!(&dst[..2], b"ij");
    assert_eq!(stream.read_at(2, &mut dst), 4);
    assert_eq!(&dst, b"cdef");
    assert_eq!(stream.read_at(10, &mut dst), 0);
    app.update_settings(|s| s.library_folders.clear()).unwrap();
    assert_eq!(stream.read_at(1, &mut dst), -1);
    app.update_settings(|s| s.library_folders.push(music.to_string_lossy().into_owned()))
        .unwrap();
    stream.cancel();
    assert_eq!(stream.read_at(1, &mut dst), -1);
    drop(stream);
    tokio::time::timeout(Duration::from_secs(3), async {
        while manager
            .eval_plugin_js(ID, "globalThis.closed", None)
            .await
            .unwrap()
            != 1
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    // A native decoder must consume the unwrapped bytes, not reopen the file.
    let audio = music.join("audio.demo");
    let mut wave = b"TESTRIFF".to_vec();
    wave.extend(192036u32.to_le_bytes());
    wave.extend(b"WAVEfmt ");
    wave.extend(16u32.to_le_bytes());
    wave.extend([1, 0, 2, 0]);
    wave.extend(48000u32.to_le_bytes());
    wave.extend(192000u32.to_le_bytes());
    wave.extend([4, 0, 16, 0]);
    wave.extend(b"data");
    wave.extend(192000u32.to_le_bytes());
    for i in 0..48000 {
        let sample = if i % 120 < 60 { 2000i16 } else { -2000i16 };
        wave.extend(sample.to_le_bytes().repeat(2));
    }
    fs::write(&audio, wave).unwrap();
    {
        use twilight_core::tae::{Engine, OutputBackend, OutputConfig};
        let engine = Engine::new().unwrap();
        let config = OutputConfig {
            output: OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        };
        engine.set_input_provider(Some(provider.clone())).unwrap();
        engine.set_output_backend(&config.output).unwrap();
        engine.set_output_device(&config.device_id).unwrap();
        engine.set_output_config(&config).unwrap();
        engine.play(&audio.to_string_lossy(), 0.).unwrap();
        let mut decoded = false;
        for _ in 0..100 {
            if engine
                .pull_bridge_audio(1024)
                .is_ok_and(|p| p.bytes.iter().any(|&b| b != 0))
            {
                decoded = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        engine.stop().unwrap();
        assert!(decoded, "no PCM received from decoder stream");
    }
    manager.set_plugin_enabled(ID, false).await.unwrap();
    assert!(!app.scanner().is_supported_audio_path(&path));
    assert!(provider.open(&path.to_string_lossy()).is_none());
    assert_eq!(
        app.scan_configured_folders(ScanMode::Full)
            .unwrap()
            .tracks_removed,
        0
    );
    rt.shutdown_async().await.unwrap();
}
