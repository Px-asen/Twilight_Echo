#![cfg(feature = "full")]
use serde_json::json;
use std::sync::Arc;
use twilight_app::playback_settings::{apply, project_runtime, read};
use twilight_core::{
    AppCore, AppCorePaths,
    tae::{DsdMode, DsdRouteSettings, Engine, OutputBackend, PlaybackInfo},
};
use twilight_ui::workspaces::settings_workspace::{
    PlaybackSettingsCommand as C, PlaybackSettingsModel,
};

fn isolated(path: &std::path::Path, route: Option<DsdRouteSettings>) -> Arc<AppCore> {
    let app = AppCore::bootstrap(AppCorePaths::isolated(path), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.audio_output = OutputBackend::from_wire("bridge-pcm");
        if let Some(route) = route {
            s.audio_processing.dsd_route = route
        }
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

#[test]
fn nested_source_route_survives_edits_failed_writes_backend_reset_and_restart() {
    let route: DsdRouteSettings=serde_json::from_value(json!({"enabled":true,"backend":" asio ","device":" asio:source-proxy ","applyToPcmToDsd":false,"strictPassthrough":true})).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let app = isolated(dir.path(), Some(route));
    let original = app.settings().snapshot().audio_processing.dsd_route;
    assert_eq!(original.device, "asio:source-proxy");
    assert_eq!(original.backend, "asio");
    select(&app, "dsdOutputMode", "native");
    apply(&app, &C::ClipGuard(false)).unwrap();
    assert_eq!(
        app.settings().snapshot().audio_processing.dsd_route,
        original
    );
    let base = app
        .playback()
        .native()
        .unwrap()
        .dsp
        .confirmed_rack()
        .unwrap()
        .0;
    let blocker = app.paths().settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    assert!(apply(&app, &C::DsdRouteStrict(false)).is_err());
    assert_eq!(
        app.settings().snapshot().audio_processing.dsd_route,
        original
    );
    assert_eq!(
        app.playback()
            .native()
            .unwrap()
            .dsp
            .confirmed_rack()
            .unwrap()
            .0,
        base
    );
    std::fs::remove_dir(blocker).unwrap();
    apply(&app, &C::DsdRouteStrict(false)).unwrap();
    select(&app, "dsdRouteBackend", "");
    let changed = app.settings().snapshot().audio_processing.dsd_route;
    assert!(changed.backend.is_empty() && changed.device.is_empty());
    assert!(changed.enabled);
    assert!(!changed.apply_to_pcm_to_dsd);
    assert!(!changed.strict_passthrough);
    apply(&app, &C::DsdRouteUpsampling(true)).unwrap();
    apply(&app, &C::DsdRouteEnabled(false)).unwrap();
    let saved = app.settings().snapshot().audio_processing;
    app.prepare_shutdown().unwrap();
    drop(app);
    let restored = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    assert_eq!(restored.settings().snapshot().audio_processing, saved);
    let m = read(&restored).unwrap().dsd;
    assert_eq!(m.mode, "native");
    assert!(!m.enabled);
    assert!(m.apply_to_pcm_to_dsd);
    assert_eq!(
        serde_json::to_value(saved.dsd_route).unwrap(),
        json!({"enabled":false,"backend":"","device":"","applyToPcmToDsd":true,"strictPassthrough":false})
    );
}

#[test]
fn dsd_modes_upsampling_and_inventory_rejections_use_confirmed_native_transactions() {
    let dir = tempfile::tempdir().unwrap();
    let app = isolated(dir.path(), None);
    for (value, mode) in [
        ("auto", DsdMode::Auto),
        ("pcm", DsdMode::Pcm),
        ("dop", DsdMode::Dop),
        ("native", DsdMode::Native),
    ] {
        select(&app, "dsdOutputMode", value);
        assert_eq!(
            app.settings().snapshot().audio_processing.dsd_output_mode,
            mode
        );
        assert_eq!(
            app.playback()
                .native()
                .unwrap()
                .dsp
                .confirmed_rack()
                .unwrap()
                .0
                .processing
                .dsd_output_mode,
            mode
        );
    }
    for mode in ["dsd64", "dsd128", "dsd256", "off"] {
        select(&app, "pcmToDsdMode", mode);
        assert_eq!(read(&app).unwrap().dsd.pcm_to_dsd, mode);
    }
    let before = app.settings().snapshot();
    for (key, value) in [
        ("dsdOutputMode", "bad"),
        ("pcmToDsdMode", "bad"),
        ("dsdRouteBackend", "not-a-backend"),
        ("dsdRouteDevice", "not-a-device"),
    ] {
        assert!(apply(&app, &C::Select(key.into(), value.into())).is_err());
        assert_eq!(
            app.settings().snapshot().audio_processing,
            before.audio_processing
        );
        assert_eq!(
            app.settings().snapshot().audio_output_config,
            before.audio_output_config
        );
    }
    let defaults: twilight_core::tae::AudioProcessingSettings =
        serde_json::from_value(json!({})).unwrap();
    assert_eq!(defaults.dsd_route, DsdRouteSettings::default());
}

#[test]
fn dsd_status_uses_engine_facts_and_clears_old_fallback_messages() {
    let mut m = PlaybackSettingsModel::default();
    let mut info = PlaybackInfo::default();
    let d = &mut info.output_info.diagnostics;
    d.dsd_route_fallback_reason = "missing_proxy".into();
    project_runtime(&info, &mut m);
    assert!(m.dsd.runtime_status.contains("missing_proxy"));
    let d = &mut info.output_info.diagnostics;
    d.dsd_route_override_active = true;
    d.dsd_route_backend = "asio".into();
    d.dsd_route_device = "proxy".into();
    project_runtime(&info, &mut m);
    assert_eq!(
        m.dsd.runtime_status,
        "DSD 正经由兼容层路由输出：asio / proxy"
    );
    assert!(m.dsd.runtime_active);
    project_runtime(&PlaybackInfo::default(), &mut m);
    assert!(m.dsd.runtime_status.is_empty());
    assert!(!m.dsd.runtime_active);
}

#[test]
fn strict_route_reaches_native_dsd_policy_without_opening_an_audio_device() {
    let dir = tempfile::tempdir().unwrap();
    let app = isolated(dir.path(), None);
    let file = dir.path().join("silent.dsf");
    let block = 4096u32;
    let data = block as u64 * 2;
    let mut dsf = b"DSD ".to_vec();
    dsf.extend(28u64.to_le_bytes());
    dsf.extend((92 + data).to_le_bytes());
    dsf.extend(0u64.to_le_bytes());
    dsf.extend(b"fmt ");
    dsf.extend(52u64.to_le_bytes());
    for v in [1u32, 0, 2, 2, 2822400, 1] {
        dsf.extend(v.to_le_bytes());
    }
    dsf.extend((block as u64 * 8).to_le_bytes());
    dsf.extend(block.to_le_bytes());
    dsf.extend(0u32.to_le_bytes());
    dsf.extend(b"data");
    dsf.extend((12 + data).to_le_bytes());
    dsf.resize(92 + data as usize, 0x69);
    std::fs::write(&file, dsf).unwrap();
    let engine = &app.playback().native().unwrap().engine;
    engine.set_output_device("48000/2").unwrap();
    apply(&app, &C::DsdRouteEnabled(true)).unwrap();
    apply(&app, &C::DsdRouteStrict(true)).unwrap();
    let error = engine
        .play(file.to_str().unwrap(), 0.)
        .unwrap_err()
        .to_string();
    assert!(error.contains("DSD") && error.contains("严格"), "{error}");
    engine.stop().unwrap();
    // Explicit PCM always bypasses the DSD-only route, even when strict is retained.
    select(&app, "dsdOutputMode", "pcm");
    engine.play(file.to_str().unwrap(), 0.).unwrap();
    let info = engine.playback_info().unwrap();
    assert_eq!(info.output_info.actual_backend, "bridge-pcm");
    assert!(!info.output_info.diagnostics.dsd_route_override_active);
    engine.stop().unwrap();
}
