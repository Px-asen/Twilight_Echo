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
        let (logical, _) = app
            .save_eq_rack(&edited, edited.clone(), None, Some(curve.clone()))
            .unwrap();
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
