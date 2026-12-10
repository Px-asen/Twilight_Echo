use serde_json::json;
use std::{fs, sync::Arc, time::Duration};
use twilight_core::{
    AppCore, AppCorePaths,
    tae::{DspGraphConfig, Engine},
};

#[test]
fn real_ack_durable_graph_rejected_write_rollback_retry_and_restart() {
    let root = tempfile::tempdir().unwrap();
    let paths = AppCorePaths::isolated(root.path());
    let engine = Arc::new(Engine::new().unwrap());
    let core = AppCore::bootstrap(paths.clone(), Some(engine.clone()), false).unwrap();
    let dsp = &core.playback().native().unwrap().dsp;
    let old = dsp.rack_state();
    let mut seeded = old.clone();
    seeded.processing.fft_resolution = 8192;
    seeded.processing.gapless = false;
    seeded.processing.direct_mode = false;
    seeded.processing.dsp_enabled = true;
    seeded.graph=serde_json::from_value::<DspGraphConfig>(json!({"version":3,"enabled":true,
        "nodes":[{"id":"eq","type":"equalizer","enabled":true,"label":"EQ","params":{"bands":[{"frequency":800,"q":1.5,"gain":-3.0,"channelMask":1}]}},
        {"id":"st","type":"stereoField","enabled":true,"pluginAbiVersion":2,"params":{"width":1.23,"balance":0.1,"unexposed":{"x":7}}},
        {"id":"limit","type":"truePeakLimiter","enabled":false,"params":{"ceilingDb":-1.5}}],
        "outputStage":{"targetSampleRateMode":"fixed","targetSampleRate":96000,"dither":"tpdf","headroomEnabled":true,"headroomGainDb":-4.5}
    })).unwrap();
    let (base, first) = core.save_dsp_rack(&old, seeded).unwrap();
    assert!(first.revision > 0);
    let mut edited = base.clone();
    edited.graph.nodes.swap(0, 1);
    edited.graph.nodes[0].enabled = false;
    edited.graph.nodes[0]
        .params
        .insert("width".into(), json!(0.85));
    let before = fs::read(&paths.settings_path).unwrap();
    let hold = paths.data_dir.join("saved.json");
    fs::rename(&paths.settings_path, &hold).unwrap();
    fs::create_dir(&paths.settings_path).unwrap();
    let error = core
        .save_dsp_rack(&base, edited.clone())
        .unwrap_err()
        .to_string();
    assert!(error.contains("保存 DSP 设置失败"), "{error}");
    assert_eq!(dsp.rack_state(), base);
    let rollback = engine.dsp_graph_status().unwrap();
    assert!(rollback.revision > first.revision);
    assert_eq!(rollback.nodes[0].id, "eq");
    assert_eq!(fs::read(&hold).unwrap(), before);
    fs::remove_dir(&paths.settings_path).unwrap();
    fs::rename(hold, &paths.settings_path).unwrap();
    let (saved, ack) = core.save_dsp_rack(&base, edited.clone()).unwrap();
    assert_eq!(saved, edited);
    assert_eq!(ack.nodes[0].id, "st");
    assert!(!ack.nodes[0].enabled);
    assert!(
        engine
            .wait_dsp_revision(ack.revision + 1, Duration::ZERO)
            .is_err()
    );
    assert!(
        core.save_dsp_rack(&base, base.clone())
            .unwrap_err()
            .to_string()
            .contains("其他操作")
    );
    assert_eq!(dsp.rack_state(), saved);
    assert_eq!(saved.graph.nodes[0].extra["pluginAbiVersion"], 2);
    drop(core);
    drop(engine);
    let restored =
        AppCore::bootstrap(paths, Some(Arc::new(Engine::new().unwrap())), false).unwrap();
    assert_eq!(
        restored.playback().native().unwrap().dsp.rack_state(),
        saved
    );
    assert_eq!(
        restored.settings().snapshot().dsp_rack_graph,
        Some(saved.graph)
    );
}
