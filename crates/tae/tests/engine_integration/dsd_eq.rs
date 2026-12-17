use super::{TempDirGuard, write_synthetic_wav};
use serde_json::json;
use std::{f64::consts::TAU, sync::Arc, time::Duration};
use tae::{
    AudioProcessingSettings, DsdMode, DspOrchestrator, DspScene, Engine, OutputBackend,
    Vst3CatalogService,
};

const RATE: usize = 192_000;
const HZ: f64 = 58.;

// Stereo DSF, one-bit first-order modulation, identical left and right channels.
fn tone() -> Vec<u8> {
    const BLOCK: u32 = 4096;
    const BLOCKS: u64 = 520;
    const BYTES: u64 = BLOCKS * BLOCK as u64;
    const DSD64: u32 = 2_822_400;
    let mut f = b"DSD ".to_vec();
    f.extend(28u64.to_le_bytes());
    f.extend((92 + 2 * BYTES).to_le_bytes());
    f.extend(0u64.to_le_bytes());
    f.extend(b"fmt ");
    f.extend(52u64.to_le_bytes());
    for v in [1, 0, 2, 2, DSD64, 1] {
        f.extend(v.to_le_bytes());
    }
    f.extend((8 * BYTES).to_le_bytes());
    f.extend(BLOCK.to_le_bytes());
    f.extend(0u32.to_le_bytes());
    f.extend(b"data");
    f.extend((12 + 2 * BYTES).to_le_bytes());
    let mut error = 0.;
    let mut phase = 0_f64;
    for _ in 0..BLOCKS {
        let mut block = [0u8; BLOCK as usize];
        for byte in &mut block {
            for bit in 0..8 {
                error += 0.25 * phase.sin();
                phase += TAU * HZ / f64::from(DSD64);
                if error >= 0. {
                    *byte |= 1 << bit;
                    error -= 1.;
                } else {
                    error += 1.;
                }
            }
        }
        f.extend_from_slice(&block);
        f.extend_from_slice(&block);
    }
    f
}

// Pulling the bridge drives the render thread and acknowledges live DSP edits.
fn level(engine: &Engine, enabled: bool) -> f64 {
    let mut left = Vec::with_capacity(RATE);
    for _ in 0..150 {
        let chunk = engine
            .pull_bridge_pcm_timeline(1920, 2, 16384)
            .unwrap()
            .unwrap();
        left.extend(chunk.pcm_samples.iter().step_by(2).copied());
        if left.len() >= RATE {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(left.len() >= RATE);
    let p = engine.playback_info().unwrap();
    assert!(p.is_dsd && p.dsd_mode == "pcm");
    assert_eq!(p.actual_sample_rate as usize, RATE);
    assert_eq!(p.eq_active, enabled);
    // Ignore startup and filter settling, then measure 29 complete cycles.
    let (mut x, mut y) = (0., 0.);
    for (i, &sample) in left[RATE / 2..RATE].iter().enumerate() {
        let phase = TAU * HZ * i as f64 / RATE as f64;
        x += phase.cos() * f64::from(sample);
        y += phase.sin() * f64::from(sample);
    }
    20. * (x.hypot(y) * 4. / RATE as f64).log10()
}

fn peq_scene(mode: DsdMode) -> (AudioProcessingSettings, DspScene) {
    let bands = json!([{"frequency":HZ,"gain":-8.0,"q":3.57,"filterType":"peak"}]);
    let scene: DspScene = serde_json::from_value(json!({
        "id":"default", "name":"Default", "graph":{"version":2,"enabled":true,"nodes":[
            {"id":"eq","type":"equalizer","params":{"mode":"parametric","bands":bands}}
        ]}
    }))
    .unwrap();
    let p = AudioProcessingSettings {
        eq_enabled: true,
        eq_mode: "parametric".into(),
        eq_bands: serde_json::from_value(bands).unwrap(),
        dsd_output_mode: mode,
        ..Default::default()
    };
    (p, scene)
}

#[test]
fn dsf_scene_peq_survives_live_toggles_and_pcm_track_changes() {
    let dir = TempDirGuard::new("dsd_peq");
    let dsf = dir.path().join("58hz.dsf");
    let wav = dir.path().join("pcm.wav");
    std::fs::write(&dsf, tone()).unwrap();
    write_synthetic_wav(&wav, 2, 48_000);
    let engine = Engine::new_in_process().unwrap();
    engine
        .set_output_backend(&OutputBackend::from_wire("bridge-pcm"))
        .unwrap();
    engine.set_output_device("192000/2").unwrap();
    let dsp = DspOrchestrator::new(engine.clone(), Arc::new(Vst3CatalogService::default()));
    let (mut p, scene) = peq_scene(DsdMode::Pcm);
    dsp.set_active_scene_id(Some(scene.id.clone()));
    dsp.set_scenes(vec![scene.clone()]);
    let mut graph = scene.graph;
    dsp.apply_state(p.clone(), graph.clone(), true).unwrap();
    engine.play(dsf.to_str().unwrap(), 0.).unwrap();
    let initial = level(&engine, true);
    for mode in [DsdMode::Pcm, DsdMode::Auto] {
        p.dsd_output_mode = mode;
        p.eq_enabled = false;
        graph.nodes[0].enabled = false;
        dsp.apply_state(p.clone(), graph.clone(), false).unwrap();
        let off = level(&engine, false);
        p.eq_enabled = true;
        graph.nodes[0].enabled = true;
        dsp.apply_state(p.clone(), graph.clone(), false).unwrap();
        let on = level(&engine, true);
        eprintln!("{mode:?}: off={off:.3} dBFS, on={on:.3} dBFS");
        assert!((on - off + 8.).abs() < 0.15 && (initial - on).abs() < 0.15);
    }
    engine.play(wav.to_str().unwrap(), 0.).unwrap();
    let pcm = engine.playback_info().unwrap();
    dsp.sync_scene_transport(&pcm).unwrap();
    assert!(!pcm.is_dsd && pcm.eq_active);
    engine.play(dsf.to_str().unwrap(), 0.).unwrap();
    dsp.sync_scene_transport(&engine.playback_info().unwrap())
        .unwrap();
    assert!((level(&engine, true) - initial).abs() < 0.15);
    engine.stop().unwrap();
}

#[test]
fn dsf_scene_peq_waits_on_passthrough_and_returns_on_pcm() {
    let dir = TempDirGuard::new("dsd_transport");
    let dsf = dir.path().join("direct.dsf");
    let wav = dir.path().join("pcm.wav");
    std::fs::write(&dsf, tone()).unwrap();
    write_synthetic_wav(&wav, 2, 48_000);
    for (mode, device) in [
        (DsdMode::Dop, "176400/2/2/0"),
        (DsdMode::Native, "2822400/2/3/0"),
    ] {
        let engine = Engine::new_in_process().unwrap();
        engine
            .set_output_backend(&OutputBackend::from_wire("bridge-stream"))
            .unwrap();
        engine.set_output_device(device).unwrap();
        let dsp = DspOrchestrator::new(engine.clone(), Arc::new(Vst3CatalogService::default()));
        let (p, scene) = peq_scene(mode);
        dsp.apply_state(
            AudioProcessingSettings {
                dsd_output_mode: mode,
                ..Default::default()
            },
            Default::default(),
            true,
        )
        .unwrap();
        engine.play(dsf.to_str().unwrap(), 0.).unwrap();
        assert_eq!(engine.playback_info().unwrap().dsd_mode, mode.as_str());
        dsp.set_active_scene_id(Some(scene.id.clone()));
        dsp.set_scenes(vec![scene.clone()]);
        dsp.apply_state(p, scene.graph.clone(), false).unwrap();
        engine.pull_bridge_audio(1024).unwrap();
        let direct = engine.playback_info().unwrap();
        assert_eq!(direct.dsd_mode, mode.as_str());
        assert!(!direct.eq_active);
        assert!(engine.dsp_graph_status().unwrap().nodes.is_empty());
        assert_eq!(dsp.graph(), scene.graph);
        engine.stop().unwrap();
        engine
            .set_output_backend(&OutputBackend::from_wire("bridge-pcm"))
            .unwrap();
        engine.set_output_device("48000/2").unwrap();
        engine.play(wav.to_str().unwrap(), 0.).unwrap();
        let pcm = engine.playback_info().unwrap();
        dsp.sync_scene_transport(&pcm).unwrap();
        engine.pull_bridge_audio(1024).unwrap();
        assert!(engine.playback_info().unwrap().eq_active, "after {mode:?}");
        engine.stop().unwrap();
    }
}
