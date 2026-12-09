use super::*;
use tae::types::OutputBackend;
use twilight_core::device_profile_settings::{NamedProfile, ProfileProcessing, ProfileSettings};
use twilight_core::playback::output_profiles::{ProfileEdit, stable};
fn preset(id: &str, device: &str) -> NamedProfile {
    serde_json::from_value(json!({"version":1,"id":id,"name":"夜间耳机","backend":"wasapi","stableDeviceId":device,"exclusiveMode":false,
"outputConfig":{"preferredBufferSize":256,"routingMode":"stereo","asioContinuityPreference":"keep"},"outputStage":{"targetSampleRate":96000,"dither":"tpdf"},"processing":{"directMode":true,"dsdOutputMode":"pcm","dsdRatePolicy":"pcm-fallback","dsdRoute":{"enabled":false,"backend":"asio","device":"usb","applyToPcmToDsd":true,"strictPassthrough":false}},"volumeCeiling":0.31,"autoApply":true})).unwrap()
}

#[test]
fn named_profile_dsd_route_survives_capture_save_switch_and_reopen() {
    use tae::types::{AudioProcessingSettings, DsdRouteSettings};
    use twilight_core::settings::SettingsStore;

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let cache = dir.path().join("cache");
    let settings = SettingsStore::new_default(&path, &cache);
    let route = DsdRouteSettings {
        enabled: true,
        backend: "asio".into(),
        device: "asio:dsd-dac".into(),
        apply_to_pcm_to_dsd: false,
        strict_passthrough: true,
    };
    let processing = AudioProcessingSettings {
        dsd_route: route.clone(),
        ..Default::default()
    };
    // The source captures processing.dsdRoute; a stale legacy output projection
    // must not replace the route or its two policy switches.
    let stale_config = OutputConfig {
        dsd_route_enabled: false,
        dsd_route_backend: "wasapi".into(),
        dsd_route_device_id: "old-device".into(),
        ..Default::default()
    };
    let mut saved = preset("strict-dsd", "main-dac");
    saved.processing = ProfileProcessing::from_current(&processing, &stale_config);
    saved.validate().unwrap();
    assert_eq!(saved.processing.dsd_route, json!(route));
    settings.update(|s| s.audio_device_profiles.named.push(saved.clone())).unwrap();
    drop(settings);

    let settings = SettingsStore::load_or_default(&path, &cache).unwrap();
    let profile = settings.snapshot().audio_device_profiles.named.remove(0);
    assert_eq!(profile, saved);
    let mut active = AudioProcessingSettings {
        eq_preamp: -4.5,
        convolver_ir_path: "retained.wav".into(),
        gapless: false,
        ..Default::default()
    };
    let mut output = stale_config;
    output.device_parameters.insert("asioContinuityPreference".into(), json!("keep"));
    profile.processing.merge(&mut active, &mut output);
    assert_eq!(active.dsd_route, route);
    assert!(output.dsd_route_enabled);
    assert_eq!(output.dsd_route_backend, "asio");
    assert_eq!(output.dsd_route_device_id, "asio:dsd-dac");
    assert_eq!(output.device_parameters["asioContinuityPreference"], "keep");
    assert_eq!(active.eq_preamp, -4.5);
    assert_eq!(active.convolver_ir_path, "retained.wav");
    assert!(!active.gapless);
    settings.update(|s| {
        s.audio_processing = active;
        s.audio_output_config = output;
        s.audio_device_profiles.active_profile_id = Some(profile.id.clone());
    }).unwrap();
    drop(settings);
    let reopened = SettingsStore::load_or_default(&path, &cache).unwrap().snapshot();
    assert_eq!(reopened.audio_processing.dsd_route, route);
    assert_eq!(reopened.audio_device_profiles.active_profile_id.as_deref(), Some("strict-dsd"));
    assert_eq!(reopened.audio_device_profiles.named[0].processing.dsd_route, json!(route));
}

#[test]
fn named_profile_dsd_route_matches_source_normalization_and_inheritance() {
    // Same inputs as src/shared/audioProcessingOptions.ts normalizeDsdRouteSettings.
    let cases = [
        (json!({"enabled":true,"backend":" asio ","device":" dac ","applyToPcmToDsd":false,"strictPassthrough":true}),
         json!({"enabled":true,"backend":"asio","device":"dac","applyToPcmToDsd":false,"strictPassthrough":true})),
        (json!({"enabled":true,"backend":" ","device":"","strictPassthrough":true}),
         json!({"enabled":true,"backend":"","device":"","applyToPcmToDsd":true,"strictPassthrough":true})),
        (json!({"enabled":false,"backend":"asio","device":"disconnected"}),
         json!({"enabled":false,"backend":"asio","device":"disconnected","applyToPcmToDsd":true,"strictPassthrough":false})),
        (json!({"enabled":1,"backend":99,"device":null,"applyToPcmToDsd":0,"strictPassthrough":"true"}),
         json!({"enabled":false,"backend":"","device":"","applyToPcmToDsd":true,"strictPassthrough":false})),
        (Value::Null,
         json!({"enabled":false,"backend":"","device":"","applyToPcmToDsd":true,"strictPassthrough":false})),
    ];
    for (input, expected) in cases {
        let mut profile = preset("normalization", "main-dac");
        profile.processing.dsd_route = input;
        profile.validate().unwrap();
        assert_eq!(profile.processing.dsd_route, expected);
        let mut processing = tae::types::AudioProcessingSettings::default();
        let mut config = OutputConfig::default();
        profile.processing.merge(&mut processing, &mut config);
        assert_eq!(json!(processing.dsd_route), expected);
        assert_eq!(config.dsd_route_enabled, expected["enabled"]);
        assert_eq!(config.dsd_route_backend, expected["backend"]);
        assert_eq!(config.dsd_route_device_id, expected["device"]);
    }
}
async fn isolated(dir: &TempDir) -> Arc<TwilightRuntime> {
    let mut cfg = TwilightRuntimeConfig::isolated(dir.path().join("profile-volume-bridge"), None);
    cfg.bundled_plugins_dir = Some(dir.path().join("empty"));
    cfg.auto_activate_bundled_providers = false;
    TwilightRuntime::bootstrap(cfg).await.unwrap()
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn named_profiles_round_trip_per_device_and_reject_missing_dac_and_stale_changes() {
    let old = json!({"version":1,"volumeCeiling":0.31,"profiles":[{"stableId":"previous-api","displayName":"旧版"},{"version":1,"id":"one","name":"Studio","stableDeviceId":"dac","backend":"wasapi","volumeCeiling":0.0}],"activeProfileId":"one"});
    let parsed: ProfileSettings = serde_json::from_value(old).unwrap();
    assert_eq!(parsed.profiles[0].stable_id, "previous-api");
    assert_eq!(parsed.named[0].volume_ceiling, 0.0);
    let printed = serde_json::to_value(&parsed).unwrap();
    assert_eq!(printed["profiles"][0]["stableId"], "previous-api");
    assert_eq!(printed["profiles"][1]["stableDeviceId"], "dac");
    assert_eq!(printed["activeProfileId"], "one");
    let dir = TempDir::new().unwrap();
    let rt = isolated(&dir).await;
    let app = rt.app();
    let player = app.playback();
    let s = app.settings();
    let snapshot = player.output_profiles(s);
    let p = preset("room-a", "disconnected:fixture");
    let a = player
        .edit_profile(s, &snapshot.state, ProfileEdit::Save(Box::new(p.clone())))
        .unwrap();
    assert!(
        player
            .edit_profile(s, &snapshot.state, ProfileEdit::Remove("room-a".into()))
            .is_err()
    );
    let mut second = p.clone();
    second.id = "room-b".into();
    second.name = "同一 DAC 第二档".into();
    second.volume_ceiling = 0.0;
    let b = player
        .edit_profile(s, &a.state, ProfileEdit::Save(Box::new(second)))
        .unwrap();
    assert_eq!(b.state.named.len(), 2);
    assert!(b.unavailable.contains_key("room-a"));
    let prev = s.snapshot();
    assert!(
        player
            .edit_profile(s, &b.state, ProfileEdit::Apply("room-a".into()))
            .is_err()
    );
    assert_eq!(s.snapshot().audio_output_config, prev.audio_output_config);
    let gone = player
        .edit_profile(s, &b.state, ProfileEdit::Remove("room-b".into()))
        .unwrap();
    assert_eq!(gone.state.named[0], p);
    rt.shutdown_async().await.unwrap();
    drop(rt);
    let rt = isolated(&dir).await;
    assert_eq!(
        rt.app().settings().snapshot().audio_device_profiles.named,
        vec![p]
    );
    rt.shutdown_async().await.unwrap();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn paired_loopback_delivers_native_audio_and_restores_paused_local_output() {
    let tmp = TempDir::new().unwrap();
    let rt = isolated(&tmp).await;
    let app = rt.app();
    let engine = Arc::new(Engine::new().unwrap());
    app.update_settings(|s| {
        s.audio_output = OutputBackend::Auto;
        s.audio_output_config.output = OutputBackend::Auto;
        s.audio_device = "auto".into();
        s.software_volume = 0.31
    })
    .unwrap();
    app.attach_native_engine(engine.clone()).unwrap();
    let identity = RemoteTlsIdentity::generate("输出桥隔离接收").unwrap();
    let token = generate_bridge_token().unwrap();
    let sink = Arc::new(MockBridgeSink::new());
    let mut server = BridgeReceiverServer::start(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        identity,
        "隔离接收器",
        token.clone(),
        sink.clone(),
    )
    .await
    .unwrap();
    let initial = rt.desktop_bridge_state().await;
    assert!(!initial.selected);
    let pair = server.uri_for_host("127.0.0.1");
    let mut inadequate = pair.clone();
    inadequate.token = "00".repeat(24);
    assert!(
        rt.desktop_connect_output(initial.revision, &inadequate.to_uri_string())
            .await
            .is_err()
    );
    assert!(!rt.desktop_bridge_state().await.selected);
    let up = rt
        .desktop_connect_output(initial.revision, &pair.to_uri_string())
        .await
        .unwrap();
    assert!(up.selected && up.connected);
    assert!(!serde_json::to_string(&up).unwrap().contains(&token));
    let f = tmp.path().join("bridge-440hz.wav");
    fs::write(&f, build_wav_bytes(2.)).unwrap();
    engine.play(f.to_str().unwrap(), 0.).unwrap();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    while sink.received.load(Ordering::Relaxed) == 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(40)).await
    }
    let playing = rt.desktop_bridge_state().await;
    assert!(
        sink.received.load(Ordering::Relaxed) > 0,
        "no decoded PCM reached receiver: {:?}, capture {:?}",
        playing,
        engine.playback_info().unwrap().state
    );
    assert!(playing.sent_frames > 0);
    assert!(
        rt.desktop_select_output(initial.revision, false)
            .await
            .is_err()
    );
    let local = rt.desktop_select_output(up.revision, false).await.unwrap();
    assert!(!local.selected && !local.connected);
    assert!(local.peer.is_some());
    let again = rt
        .desktop_select_output(local.revision, true)
        .await
        .unwrap();
    assert!(again.connected);
    let _ = rt
        .desktop_select_output(again.revision, false)
        .await
        .unwrap();
    server.shutdown().await;
    rt.shutdown_async().await.unwrap()
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn available_shared_dac_apply_is_silent_and_persists_only_an_acknowledged_preset() {
    let tmp = TempDir::new().unwrap();
    let rt = isolated(&tmp).await;
    let app = rt.app();
    app.update_settings(|s| {
        s.audio_output = OutputBackend::Null;
        s.software_volume = 0.
    })
    .unwrap();
    app.attach_native_engine(Arc::new(Engine::new().unwrap()))
        .unwrap();
    let playback = app.playback();
    let settings = app.settings();
    let snap = playback.output_profiles(settings);
    let devices = tae::types::device_options_for_output(&OutputBackend::Wasapi, &snap.devices);
    let Some(d) = devices.iter().find(|d| {
        !stable(d).is_empty() && devices.iter().filter(|v| stable(v) == stable(d)).count() == 1
    }) else {
        eprintln!("isolated host has no unique WASAPI shared DAC; physical apply unavailable");
        rt.shutdown_async().await.unwrap();
        return;
    };
    let mut p = preset("shared-silent", stable(d));
    p.volume_ceiling = 0.;
    p.output_config = snap.current.output_config;
    p.output_stage = snap.current.output_stage;
    p.processing = snap.current.processing;
    p.auto_apply = false;
    let a = playback
        .edit_profile(settings, &snap.state, ProfileEdit::Save(Box::new(p)))
        .unwrap();
    let applied = playback
        .edit_profile(
            settings,
            &a.state,
            ProfileEdit::Apply("shared-silent".into()),
        )
        .unwrap();
    assert_eq!(
        applied.state.active_profile_id.as_deref(),
        Some("shared-silent")
    );
    assert_eq!(applied.state.volume_ceiling, 0.);
    assert_eq!(app.settings().snapshot().audio_device, d.id);
    assert_eq!(playback.set_volume(0.8).unwrap(), 0.);
    eprintln!(
        "confirmed real idle shared DAC, volume ceiling 0: {}",
        d.label
    );
    rt.shutdown_async().await.unwrap()
}
