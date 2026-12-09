#![cfg(feature = "full")]
use serde_json::json;
use std::{path::Path, sync::Arc};
use twilight_app::playback_settings::apply;
use twilight_core::{AppCore, AppCorePaths, tae};
use twilight_ui::workspaces::settings_workspace::{DspSetting as D, PlaybackSettingsCommand as C};
fn start(dir: &Path) -> Arc<AppCore> {
    let app = AppCore::bootstrap(AppCorePaths::isolated(dir), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into()
    })
    .unwrap();
    app.attach_native_engine(Arc::new(tae::Engine::new().unwrap()))
        .unwrap();
    app.playback()
        .edit_output_parameter(
            app.settings(),
            twilight_core::playback::OutputChange::BufferFrames(0),
        )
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
fn impulse() -> Vec<u8> {
    let bytes = 48u32 * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((bytes + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(48000u32.to_le_bytes());
    wav.extend(96000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    wav.extend(32767i16.to_le_bytes());
    wav.resize(44 + bytes as usize, 0);
    wav
}
#[test]
fn presets_strength_and_decode_settings_commit_only_the_selected_rack_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let app = start(tmp.path());
    let n = app.playback().native().unwrap();
    let base = n.dsp.rack_state();
    let mut next = base.clone();
    let marker: tae::DspNode = serde_json::from_value(
        json!({"id":"kept-meter","type":"meter","enabled":true,"params":{"tapLabel":"kept"}}),
    )
    .unwrap();
    next.graph
        .nodes
        .retain(|n| n.node_type != tae::DspNodeType::LoudnessMeter);
    next.graph.nodes.push(marker);
    next.graph.output_stage.headroom_gain_db = -4.5;
    app.save_dsp_rack(&base, next).unwrap();
    for c in [
        C::Dsp(D::HeadphonePreset),
        C::Number("dsp.strength".into(), 37.),
        C::Number("dsp.delay".into(), 0.5),
        C::Number("dsp.cutoff".into(), 1310.),
        C::Select("dsp.replay".into(), "album".into()),
        C::Number("dsp.preamp".into(), -1.2),
        C::Number("dsp.fallback".into(), 3.5),
        C::Dsp(D::ReplayClip(false)),
        C::Select("dsp.dsd-rate".into(), "exact".into()),
        C::Select("dsp.sacd".into(), "multichannel".into()),
        C::Select("dsp.fft".into(), "4096".into()),
        C::Dsp(D::Fft(false)),
    ] {
        apply(&app, &c).unwrap();
    }
    let (rack, ack) = n.dsp.confirmed_rack().unwrap();
    assert!(ack.revision > 0);
    let p = &rack.processing;
    assert_eq!(p.crossfeed_strength, 0.37);
    assert_eq!(p.crossfeed_delay_ms, 0.5);
    assert_eq!(p.crossfeed_cutoff_hz, 1310.);
    assert!(p.dsp_enabled && p.crossfeed_enabled && !p.eq_enabled);
    assert_eq!(p.replay_gain_preamp, -1.2);
    assert_eq!(p.replay_gain_fallback, 3.5);
    assert!(!p.replay_gain_clip);
    assert_eq!(p.volume_normalization, tae::ReplayGainMode::Album);
    assert_eq!(p.sacd_program_mode, "multichannel");
    assert_eq!(p.dsd_rate_policy, "exact");
    assert_eq!(p.fft_resolution, 4096);
    assert!(!p.fft_enabled);
    assert_eq!(rack.graph.output_stage.headroom_gain_db, -4.5);
    assert_eq!(
        rack.graph
            .nodes
            .iter()
            .find(|n| n.id == "kept-meter")
            .unwrap()
            .params["tapLabel"],
        "kept"
    );
    assert_eq!(
        rack.graph
            .nodes
            .iter()
            .find(|n| n.node_type == tae::DspNodeType::Crossfeed)
            .unwrap()
            .params["strength"],
        0.37
    );
    let saved = app.settings().snapshot();
    assert_eq!(saved.audio_processing, *p);
    assert!(apply(&app, &C::Select("dsp.fft".into(), "1".into())).is_err());
    assert_eq!(n.dsp.confirmed_rack().unwrap().0, rack);
    let block = app.paths().settings_path.with_extension("json.tmp");
    std::fs::create_dir(&block).unwrap();
    assert!(apply(&app, &C::Dsp(D::DynamicPreset)).is_err());
    assert_eq!(n.dsp.confirmed_rack().unwrap().0, rack);
    assert_eq!(app.settings().snapshot().audio_processing, *p);
    std::fs::remove_dir(&block).unwrap();
    apply(&app, &C::Dsp(D::DynamicPreset)).unwrap();
    apply(&app, &C::Dsp(D::Bypass)).unwrap();
    drop(app);
    let restored = start(tmp.path());
    let p = restored.settings().snapshot().audio_processing;
    assert!(!p.dsp_enabled && p.direct_mode && p.eq_enabled && !p.crossfeed_enabled);
    assert_eq!(p.crossfeed_strength, 0.37);
    assert_eq!(p.volume_normalization, tae::ReplayGainMode::Album);
}
#[test]
fn a_real_impulse_is_acknowledged_invalid_edit_restores_previous_filter_and_reset_clears_it() {
    let tmp = tempfile::tempdir().unwrap();
    let app = start(tmp.path());
    let path = tmp.path().join("Room impulse.wav");
    std::fs::write(&path, impulse()).unwrap();
    let n = app.playback().native().unwrap();
    apply(&app, &C::Dsp(D::SetIr(path.clone()))).unwrap();
    let ir = n.engine.convolver_info().unwrap();
    assert!(
        ir.loaded && ir.length_frames == 48,
        "native IR readback: {ir:?}"
    );
    let rack = n.dsp.confirmed_rack().unwrap().0;
    let node = rack
        .graph
        .nodes
        .iter()
        .find(|n| n.node_type == tae::DspNodeType::Convolver)
        .unwrap();
    assert!(rack.processing.convolver_enabled && node.enabled);
    assert_eq!(
        node.params["impulseResponsePath"],
        path.to_string_lossy().as_ref()
    );
    let bad = tmp.path().join("invalid.wav");
    std::fs::write(&bad, b"not an IR").unwrap();
    assert!(apply(&app, &C::Dsp(D::SetIr(bad))).is_err());
    assert_eq!(n.dsp.confirmed_rack().unwrap().0, rack);
    apply(&app, &C::Dsp(D::ResetIr)).unwrap();
    let rack = n.dsp.confirmed_rack().unwrap().0;
    let node = rack
        .graph
        .nodes
        .iter()
        .find(|n| n.node_type == tae::DspNodeType::Convolver)
        .unwrap();
    assert!(!rack.processing.convolver_enabled && !node.enabled);
    assert_eq!(node.params["impulseResponsePath"], "");
}

#[test]
fn vst_settings_reopen_with_an_explicit_empty_list_and_failed_save_never_changes_live_state() {
    let tmp = tempfile::tempdir().unwrap();
    let app = start(tmp.path());
    let pb = app.playback();
    let empty = tmp.path().join("empty-vst");
    std::fs::create_dir(&empty).unwrap();
    for root in pb.vst3_scan_roots() {
        apply(&app, &C::Dsp(D::RemoveVstRoot(root))).unwrap();
    }
    apply(&app, &C::Dsp(D::AddVstRoot(empty.clone()))).unwrap();
    assert_eq!(pb.vst3_scan_roots(), vec![empty.clone()]);
    apply(&app, &C::Dsp(D::VstEnabled(true))).unwrap();
    if pb.native().unwrap().vst3.helpers_present() {
        apply(&app, &C::Dsp(D::RescanVst)).unwrap();
    }
    apply(&app, &C::Dsp(D::RemoveVstRoot(empty))).unwrap();
    apply(&app, &C::Dsp(D::VstEnabled(false))).unwrap();
    let block = app
        .paths()
        .data_dir
        .join("dsp-vst3")
        .join("vst3-catalog.json.tmp");
    assert!(block.with_extension("").exists());
    std::fs::create_dir(&block).unwrap();
    assert!(apply(&app, &C::Dsp(D::VstEnabled(true))).is_err());
    assert!(!pb.vst3_enabled());
    std::fs::remove_dir(block).unwrap();
    drop(app);
    let reopened = start(tmp.path());
    assert!(!reopened.playback().vst3_enabled());
    assert!(reopened.playback().vst3_scan_roots().is_empty());
}
