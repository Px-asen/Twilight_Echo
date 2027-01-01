#![cfg(feature = "full")]
use std::{path::Path, sync::Arc};
use twilight_core::{
    AppCore, AppCorePaths,
    eq_settings::{AutoPreamp, HeadphoneCompensation},
    tae,
};
fn start(root: &Path) -> Arc<AppCore> {
    let app = AppCore::bootstrap(AppCorePaths::isolated(root), None, false).unwrap();
    app.update_settings(|s| {
        s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
        s.watch_library = false;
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
fn band(f: f64, g: f64, mask: u32) -> tae::EqBand {
    tae::EqBand {
        frequency: f,
        gain: g,
        q: 1.,
        filter_type: "peak".into(),
        enabled: true,
        channel_mask: Some(mask),
    }
}
// One second of 1 kHz stereo. Compare the settled half to the same bridge in bypass.
fn tone_level(engine: &tae::Engine, path: &Path, active: bool) -> f64 {
    let mut wav = b"RIFF".to_vec();
    wav.extend(192036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 2, 0]);
    wav.extend(48000u32.to_le_bytes());
    wav.extend(192000u32.to_le_bytes());
    wav.extend([4, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(192000u32.to_le_bytes());
    for i in 0..48000 {
        let sample = (8000. * (std::f64::consts::TAU * i as f64 / 48.).sin()) as i16;
        wav.extend(sample.to_le_bytes());
        wav.extend(sample.to_le_bytes());
    }
    std::fs::write(path, wav).unwrap();
    engine.play(path.to_str().unwrap(), 0.).unwrap();
    let mut left = Vec::new();
    for _ in 0..150 {
        if let Some(chunk) = engine.pull_bridge_pcm_timeline(960, 2, 16384).unwrap() {
            left.extend(chunk.pcm_samples.iter().step_by(2).copied());
        }
        if left.len() >= 36000 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(left.len() >= 36000);
    assert_eq!(engine.playback_info().unwrap().eq_active, active);
    let status = engine.dsp_graph_status().unwrap();
    assert_eq!(status.nodes.iter().any(|n| n.node_type == "equalizer" && n.active), active);
    engine.stop().unwrap();
    let power = left[24000..36000].iter().map(|&x| f64::from(x).powi(2)).sum::<f64>();
    assert!(power > 0.);
    10. * (power / 12000.).log10()
}

#[test]
fn empty_rack_renders_eq_and_opra_and_restores_legacy_settings() {
    let root = tempfile::tempdir().unwrap();
    let dry;
    {
        let app = start(root.path());
        let native = app.playback().native().unwrap();
        let base = native.dsp.rack_state();
        assert!(base.graph.nodes.is_empty());
        dry = tone_level(&native.engine, &root.path().join("dry.wav"), false);
        let curve = HeadphoneCompensation {
            enabled: true,
            eq_id: "flat".into(),
            preamp_db: -6.,
            bands: vec![band(1000., 0., u32::MAX)],
            ..Default::default()
        };
        let (corrected, ack) = app.save_eq_rack(&base, base.clone(), None, Some(curve)).unwrap();
        assert_eq!(ack.nodes.len(), 1);
        assert!(ack.nodes[0].enabled && ack.nodes[0].node_type == "equalizer");
        assert_eq!(corrected.graph.nodes[0].params["preampDb"], 0.);
        let opra = tone_level(&native.engine, &root.path().join("opra.wav"), true) - dry;
        eprintln!("OPRA relative to bypass: {opra:.3} dB");
        assert!((opra + 6.).abs() < 0.15, "OPRA: {opra} dB");
        let mut manual = corrected.clone();
        manual.processing.eq_preamp = -18.;
        let (saved, _) = app.save_eq_rack(
            &corrected, manual, None, Some(HeadphoneCompensation::default()),
        ).unwrap();
        assert_eq!(saved.graph.nodes[0].params["preampDb"], -18.);
    }
    let path = AppCorePaths::isolated(root.path()).settings_path;
    let mut raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    raw["dspRackGraph"]["nodes"] = serde_json::json!([]);
    std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
    {
        let app = start(root.path());
        let native = app.playback().native().unwrap();
        let base = native.dsp.rack_state();
        assert_eq!(base.graph.nodes.len(), 1);
        assert!(native.engine.dsp_graph_status().unwrap().nodes[0].enabled);
        let eq = tone_level(&native.engine, &root.path().join("eq.wav"), true) - dry;
        eprintln!("EQ preamp relative to bypass: {eq:.3} dB");
        assert!((eq + 18.).abs() < 0.15, "EQ: {eq} dB");
        let mut graphic = base.clone();
        assert_eq!(graphic.processing.eq_bands.len(), 10);
        for band in &mut graphic.processing.eq_bands {
            band.gain = -18.;
        }
        let (graphic, ack) = app.save_dsp_rack(&base, graphic).unwrap();
        assert!(ack.nodes[0].enabled);
        let cut = tone_level(&native.engine, &root.path().join("graphic.wav"), true) - dry;
        eprintln!("EQ preamp and ten bands relative to bypass: {cut:.3} dB");
        assert!(cut < -30., "graphic EQ: {cut} dB");
        let mut removed = graphic.clone();
        removed.graph.nodes.clear();
        let (off, ack) = app.save_dsp_rack(&graphic, removed).unwrap();
        assert!(!off.processing.eq_enabled && ack.nodes.is_empty());
    }
    let app = start(root.path());
    assert!(app.playback().native().unwrap().dsp.graph().nodes.is_empty());
}

#[test]
fn headphone_overlay_is_reversible_on_real_bridge_and_reapplied_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let manual = band(820., 3., 2);
    let head = band(102., -4., u32::MAX);
    let curve = HeadphoneCompensation {
        enabled: true,
        eq_id: "eq-reference".into(),
        product_name: "Fixture".into(),
        preamp_db: -2.75,
        bands: vec![head.clone()],
        ..Default::default()
    };
    {
        let app = start(root.path());
        let native = app.playback().native().unwrap();
        let base = native.dsp.rack_state();
        let mut next = base.clone();
        next.processing.dsp_enabled = true;
        next.processing.direct_mode = false;
        next.processing.eq_enabled = true;
        next.processing.eq_mode = "parametric".into();
        next.processing.eq_preamp = -1.5;
        next.processing.eq_bands = vec![manual.clone()];
        next.graph.enabled = true;
        next.graph.bypass_all = false;
        let (edited, _) = app
            .save_eq_rack(
                &base,
                next,
                Some(AutoPreamp {
                    enabled: true,
                    manual_db: Some(-1.5),
                }),
                None,
            )
            .unwrap();
        let (logical, ack) = app
            .save_eq_rack(&edited, edited.clone(), None, Some(curve.clone()))
            .unwrap();
        assert!(ack.nodes[0].enabled);
        assert_eq!(logical.graph.nodes[0].params["bands"], serde_json::json!([manual]));
        let actual = native.engine.dsp_config().unwrap();
        assert_eq!(logical.processing.eq_bands, vec![manual.clone()]);
        assert_eq!(app.settings().snapshot().audio_processing.eq_preamp, -1.5);
        assert_eq!(actual.eq_preamp, -4.25);
        assert_eq!(actual.eq_bands, vec![head.clone(), manual.clone()]);
        let temp = app.paths().settings_path.with_extension("json.tmp");
        std::fs::create_dir(&temp).unwrap();
        let off = HeadphoneCompensation {
            enabled: false,
            ..curve.clone()
        };
        assert!(
            app.save_eq_rack(&logical, logical.clone(), None, Some(off))
                .is_err()
        );
        std::fs::remove_dir(&temp).unwrap();
        assert!(app.settings().snapshot().headphone_compensation.enabled);
        assert_eq!(native.engine.dsp_config().unwrap().eq_preamp, -4.25);
    }
    // The Electron scene stores the already stacked branch, unlike the GPUI editable rack.
    // A migrated profile must not apply the correction twice on its first GPUI restart.
    let path = AppCorePaths::isolated(root.path()).settings_path;
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    raw["dspRackGraph"]["nodes"] = serde_json::json!([{"id":"eq","type":"equalizer","enabled":true,"params":{"mode":"parametric","preampDb":-4.25,"bands":[head,manual]}}]);
    std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
    {
        let app = start(root.path());
        let native = app.playback().native().unwrap();
        let base = native.dsp.rack_state();
        assert_eq!(base.processing.eq_bands, vec![manual.clone()]);
        assert_eq!(
            native.engine.dsp_config().unwrap().eq_bands,
            vec![head.clone(), manual.clone()]
        );
        assert_eq!(
            app.settings()
                .snapshot()
                .audio_eq_auto_preamp
                .unwrap()
                .manual_db,
            Some(-1.5)
        );
        let mut bypass = base.clone();
        bypass.processing.eq_enabled = false;
        let (disabled, _) = app.save_dsp_rack(&base, bypass).unwrap();
        assert!(!native.engine.dsp_graph_status().unwrap().nodes[0].active);
        assert_eq!(
            native.engine.dsp_config().unwrap().eq_bands,
            vec![manual.clone()]
        );
        assert!(app.settings().snapshot().headphone_compensation.enabled);
        let mut back = disabled.clone();
        back.processing.eq_enabled = true;
        let (enabled, _) = app.save_dsp_rack(&disabled, back).unwrap();
        assert_eq!(native.engine.dsp_config().unwrap().eq_bands.len(), 2);
        app.save_eq_rack(
            &enabled,
            enabled.clone(),
            None,
            Some(HeadphoneCompensation {
                enabled: false,
                ..curve
            }),
        )
        .unwrap();
        assert_eq!(native.engine.dsp_config().unwrap().eq_preamp, -1.5);
        assert_eq!(native.engine.dsp_config().unwrap().eq_bands, vec![manual]);
        assert_eq!(
            app.settings().snapshot().headphone_compensation.bands,
            vec![head]
        );
    }
}
