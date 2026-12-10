#![cfg(feature = "full")]
use serde_json::{Value, json};
use std::sync::Arc;
use twilight_app::playback_settings::{apply, read};
use twilight_core::{
    AppCore, AppCorePaths, AppSettings,
    tae::{Engine, OutputBackend},
};
use twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand as C;

fn isolated(path: &std::path::Path) -> Arc<AppCore> {
    let app = AppCore::bootstrap(AppCorePaths::isolated(path), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.audio_output = OutputBackend::from_wire("bridge-pcm");
        s.audio_output_config
            .device_parameters
            .insert("driverExtension".into(), json!({"retained":true}));
    })
    .unwrap();
    app.attach_native_engine(Arc::new(Engine::new().unwrap()))
        .unwrap();
    assert_eq!(
        app.playback()
            .native()
            .unwrap()
            .engine
            .playback_info()
            .unwrap()
            .output_info
            .actual_backend,
        "bridge-pcm"
    );
    app
}
fn select(app: &AppCore, key: &str, value: &str) {
    apply(app, &C::Select(key.into(), value.into())).unwrap();
}
fn number(app: &AppCore, key: &str, value: f64) {
    apply(app, &C::Number(key.into(), value)).unwrap();
}

#[test]
fn source_normalization_contract_matches_defaults_limits_and_fractional_values() {
    let contract: Value =
        serde_json::from_str(include_str!("fixtures/playback-engine-source.json")).unwrap();
    for case in contract["cases"].as_array().unwrap() {
        let mut s = AppSettings {
            audio_output_config: serde_json::from_value(case["input"].clone()).unwrap(),
            ..Default::default()
        };
        s.normalize(std::path::Path::new("test-cache"));
        let actual = serde_json::to_value(s.audio_output_config).unwrap();
        for (key, value) in case["expected"].as_object().unwrap() {
            if value.is_number() {
                assert_eq!(
                    actual[key].as_f64(),
                    value.as_f64(),
                    "input {} key {key}",
                    case["input"]
                );
            } else {
                assert_eq!(&actual[key], value, "input {} key {key}", case["input"]);
            }
        }
    }
}

#[test]
fn advanced_choices_and_numbers_commit_preserve_extensions_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let app = isolated(dir.path());
    for frames in [0, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768] {
        select(&app, "preferredBufferSize", &frames.to_string());
        assert_eq!(read(&app).unwrap().engine.buffer_frames, frames);
    }
    for mode in [
        "auto",
        "stereo",
        "stereo-to-5.1",
        "stereo-to-7.1",
        "mono-to-stereo",
        "mono-to-multichannel",
    ] {
        select(&app, "routingMode", mode);
        assert_eq!(
            app.playback()
                .native()
                .unwrap()
                .engine
                .playback_info()
                .unwrap()
                .output_info
                .channel_routing_mode,
            mode
        );
    }
    for (value, expected) in [(0., 0), (1., 0), (16.9, 15), (300., 255)] {
        number(&app, "asioOutputChannelStart", value);
        assert_eq!(
            app.settings()
                .snapshot()
                .audio_output_config
                .device_parameters["asioOutputChannelStart"],
            expected
        );
        assert_eq!(
            read(&app).unwrap().engine.asio_channel_start,
            expected as u32 + 1
        );
    }
    for (key, value, expected) in [
        ("upmixCenterGain", 0.754, 0.754),
        ("upmixLfeGain", 3., 2.),
        ("upmixLfeLowpassHz", 900., 500.),
        ("upmixSurroundGain", -3., 0.),
        ("upmixSideGain", 0.33, 0.33),
        ("upmixSurroundDelayMs", 101., 100.),
    ] {
        number(&app, key, value);
        assert_eq!(
            app.settings()
                .snapshot()
                .audio_output_config
                .device_parameters[key],
            json!(expected)
        );
    }
    apply(&app, &C::WasapiPushMode(true)).unwrap();
    let saved = app.settings().snapshot().audio_output_config;
    assert_eq!(
        saved.device_parameters["driverExtension"],
        json!({"retained":true})
    );
    assert!(read(&app).unwrap().engine.wasapi_push);
    app.prepare_shutdown().unwrap();
    drop(app);
    let restored = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    assert_eq!(restored.settings().snapshot().audio_output_config, saved);
}

#[test]
fn rejected_changes_and_failed_persistence_restore_the_previous_output_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let app = isolated(dir.path());
    select(&app, "preferredBufferSize", "1024");
    number(&app, "upmixCenterGain", 0.8123);
    let saved = app.settings().snapshot().audio_output_config;
    let committed = app.playback().native().unwrap().router.committed_config();
    let blocker = app.paths().settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    for command in [
        C::Number("upmixCenterGain".into(), 1.2),
        C::Select("routingMode".into(), "stereo-to-7.1".into()),
        C::WasapiPushMode(true),
    ] {
        assert!(apply(&app, &command).is_err());
        assert_eq!(app.settings().snapshot().audio_output_config, saved);
        assert_eq!(
            app.playback().native().unwrap().router.committed_config(),
            committed
        );
    }
    std::fs::remove_dir(blocker).unwrap();
    for command in [
        C::Number("upmixCenterGain".into(), f64::NAN),
        C::Number("bad".into(), 1.),
        C::Select("preferredBufferSize".into(), "32769".into()),
        C::Select("routingMode".into(), "bad".into()),
    ] {
        assert!(apply(&app, &command).is_err());
    }
    assert_eq!(app.settings().snapshot().audio_output_config, saved);
    number(&app, "upmixCenterGain", 1.2);
    select(&app, "playbackPolicy", "continuity-first");
    assert!(
        apply(
            &app,
            &C::Select("routingMode".into(), "stereo-to-5.1".into())
        )
        .is_err()
    );
    assert_eq!(read(&app).unwrap().engine.routing, "auto");
}

#[test]
fn upmix_parameters_change_rendered_pcm_without_opening_a_receiver_or_sound_device() {
    let dir = tempfile::tempdir().unwrap();
    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.software_volume = 1.;
        s.audio_output = OutputBackend::from_wire("bridge-stream");
        s.audio_device = "48000/6/1/63".into();
    })
    .unwrap();
    app.attach_native_engine(Arc::new(Engine::new().unwrap()))
        .unwrap();
    select(&app, "routingMode", "stereo-to-5.1");
    let file = dir.path().join("stereo.wav");
    let frames = 48000u32;
    let bytes = frames * 4;
    let mut wav = b"RIFF".to_vec();
    wav.extend((bytes + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(48000u32.to_le_bytes());
    wav.extend(192000u32.to_le_bytes());
    wav.extend(4u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    for _ in 0..frames {
        wav.extend(1000i16.to_le_bytes());
        wav.extend(500i16.to_le_bytes());
    }
    std::fs::write(&file, wav).unwrap();
    let engine = &app.playback().native().unwrap().engine;
    for gain in [0.25, 1.25] {
        number(&app, "upmixCenterGain", gain);
        engine.play(file.to_str().unwrap(), 0.).unwrap();
        let info = engine.playback_info().unwrap();
        assert_eq!(info.output_info.actual_backend, "bridge-stream");
        assert_eq!(info.actual_channels, 6);
        let mut checked = false;
        for _ in 0..20 {
            let pcm = engine.pull_bridge_audio(256).unwrap();
            assert_eq!(pcm.info.pcm.channels, 6);
            assert_eq!(pcm.info.wire_format,1);
            let samples:Vec<f32>=pcm.bytes.chunks_exact(4).map(|b|f32::from_le_bytes(b.try_into().unwrap())).collect();
            for frame in samples.chunks_exact(6) {
                if (frame[0] + frame[1]).abs() > 0.001 {
                    assert!(
                        (frame[2] as f64 / (frame[0] + frame[1]) as f64 - gain).abs() < 0.002,
                        "center gain {gain}: {frame:?}"
                    );
                    checked = true;
                }
            }
            if checked {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(checked, "no nonzero capture frames");
        engine.stop().unwrap();
    }
}
