//! Real FFI & helper executable integration tests for `tae` against `twilight-audio-engine.dll`.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tae::analysis::{
    AnalysisPoolConfig, AnalysisPriority, AudioAnalysisPool, LibraryLoudnessManager,
    LoudnessAnalysisManager, VisualizationTap, decode_waveform_peaks_base64,
    refresh_queue_replay_gain_tags,
};
use tae::automix::TwilightAutoMixCoordinator;
use tae::dsp::{
    AUDITION_MAX_TRUE_PEAK_DB, AUDITION_TOLERANCE_LU, AuditionBranch, DspAuditionManager,
    DspOrchestrator,
};
use tae::ffi::{Engine, EngineEventKind, InputProvider, MemoryInputStream, SeekableInputStream};
use tae::router::OutputRouter;
use tae::types::{
    AudioProcessingSettings, AutoMixMode, DitherMode, DspGraphConfig, DspNode, DspNodeType,
    LoudnessAnalysisOptions, LoudnessGroupMode, LoudnessInputGroup, LoudnessInputTrack,
    OutputBackend, OutputConfig, OutputStageConfig, QueueItem, ResampleFilter, TargetSampleRate,
    TargetSampleRateMode, VisualizationOptions,
};
use tae::vst3::{
    ASIO_HELPER_EXE, VST3_HOST_EXE, VST3_SCANNER_EXE, Vst3CatalogService, run_helper_self_test,
};

static FILE_SEQ: AtomicU64 = AtomicU64::new(1);

#[path = "engine_integration/dsd_eq.rs"]
mod dsd_eq;

struct TempDirGuard(PathBuf);
impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let id = FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("tae_int_{prefix}_{}_{}", std::process::id(), id));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Generates a clean PCM-16 stereo WAV with rhythmic pulses at 120 BPM so BPM, EBU R128
/// loudness, metadata, AutoMix, and EQ calibration have realistic audio signal.
fn build_synthetic_wav_bytes(duration_secs: u32, sample_rate: u32) -> Vec<u8> {
    let channels: u16 = 2;
    let total_frames = duration_secs * sample_rate;
    let data_bytes = total_frames * u32::from(channels) * 2;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);

    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16_u32.to_le_bytes()); // PCM fmt chunk size
    buf.extend_from_slice(&1_u16.to_le_bytes()); // PCM linear
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    let byte_rate = sample_rate * u32::from(channels) * 2;
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    let block_align = channels * 2;
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&16_u16.to_le_bytes()); // bits per sample
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());

    let two_pi = std::f64::consts::TAU;
    for i in 0..total_frames {
        let t = f64::from(i) / f64::from(sample_rate);
        // Sharp percussive transient click every 0.500s (exactly 120 BPM) + low harmonic pulse
        let beat_pos_sec = t % 0.5;
        let transient = if beat_pos_sec < 0.035 {
            let k = (-beat_pos_sec * 120.0).exp();
            0.82 * k * (two_pi * 110.0 * t).sin() + 0.30 * k * (two_pi * 1760.0 * t).sin()
        } else {
            0.04 * (two_pi * 220.0 * t).sin()
        };
        let left = transient.clamp(-0.95, 0.95);
        let right = (transient * 0.98).clamp(-0.95, 0.95);
        let sl = (left * 32_767.0) as i16;
        let sr = (right * 32_767.0) as i16;
        buf.extend_from_slice(&sl.to_le_bytes());
        buf.extend_from_slice(&sr.to_le_bytes());
    }
    buf
}

fn write_synthetic_wav(path: &Path, duration_secs: u32, sample_rate: u32) {
    let bytes = build_synthetic_wav_bytes(duration_secs, sample_rate);
    let mut f = File::create(path).unwrap();
    f.write_all(&bytes).unwrap();
}

struct MockMemoryProvider {
    wav_bytes: Arc<[u8]>,
}

impl InputProvider for MockMemoryProvider {
    fn open(&self, source: &str) -> Option<Box<dyn SeekableInputStream>> {
        if source == "memory://synthetic.wav" {
            Some(Box::new(MemoryInputStream::new(Arc::clone(
                &self.wav_bytes,
            ))))
        } else {
            None
        }
    }
}

#[test]
fn engine_lifecycle_capabilities_backends_devices_and_logs() {
    assert!(!tae::engine_version().is_empty());
    let engine = Engine::new().expect("create native TAE engine");
    let event_rx = engine.subscribe_events();

    let caps = engine.capabilities().expect("GetEngineCapabilities");
    assert!(!caps.version.is_empty());
    assert!(!caps.default_backend.is_empty());
    assert!(caps.features.ffmpeg);
    assert!(caps.features.wasapi);
    assert!(caps.features.loudness_analysis);
    assert!(!caps.backends.is_empty());
    assert!(!caps.backend_capabilities.is_empty());
    assert!(!caps.dsd_modes.is_empty());

    let backends = engine.enumerate_backends().expect("EnumerateBackends");
    assert!(!backends.is_empty());
    assert!(backends.iter().any(|b| b.id == "wasapi" && b.available));

    let devices = engine.enumerate_devices().expect("EnumerateDevices");
    assert!(!devices.is_empty());
    let dsp_status = engine.dsp_graph_status().expect("GetDspGraphStatus");
    assert_eq!(dsp_status.revision, 0);

    // Non-default QueueState + QueueChange event roundtrip
    let q_items = vec![
        QueueItem {
            id: "q-1".into(),
            source: "nonexistent-1.wav".into(),
            title: Some("Track One".into()),
            ..Default::default()
        },
        QueueItem {
            id: "q-2".into(),
            source: "nonexistent-2.wav".into(),
            title: Some("Track Two".into()),
            ..Default::default()
        },
    ];
    engine.load_queue(&q_items, 0).expect("LoadQueue");
    let qs = engine.queue_state().expect("GetQueueState");
    assert_eq!(qs.size, 2);
    assert_eq!(qs.current_index, 0);
    assert!(qs.revision >= 1);
    assert!(!qs.play_mode.is_empty());

    let mut saw_queue_change = false;
    while let Ok(ev) = event_rx.try_recv() {
        if ev.kind == EngineEventKind::QueueChange {
            saw_queue_change = true;
        }
    }
    assert!(
        saw_queue_change,
        "expected native `queue-change` event on EventHub"
    );

    let pb = engine.playback_info().expect("GetPlaybackInfo");
    assert_eq!(pb.state, tae::PlaybackState::Stopped);
    assert!(pb.queue_revision >= 1);
    assert!(!pb.output_backend.is_empty());
    assert!(!pb.output_info.backend.is_empty());
    assert!(!pb.play_mode.is_empty());
    assert_eq!(pb.output_info.access_mode, "shared");
    assert_eq!(pb.output_info.device_path_kind, "default");
    assert_eq!(pb.output_info.dsd_rate_policy, "pcm-fallback");
    assert!(!pb.output_info.perfect_reason_code.is_empty());

    let _diag = engine.diagnostic_log(0, 32).expect("GetDiagnosticLog");
}

#[test]
fn real_wav_metadata_bpm_loudness_render_and_custom_input_provider() {
    let tmp = TempDirGuard::new("audio_analysis");
    let wav_path = tmp.path().join("tone_120bpm.wav");
    write_synthetic_wav(&wav_path, 16, 44_100);
    let wav_str = wav_path.to_string_lossy().into_owned();

    let engine = Engine::new().unwrap();

    // 1. Metadata
    let meta = engine.metadata(&wav_str).expect("GetMetadata");
    assert_eq!(meta.sample_rate, 44_100);
    assert_eq!(meta.channels, 2);
    assert!(meta.effective_duration_ms() > 15_000.0);

    // 2. BPM
    let bpm = engine.analyze_bpm(&wav_str, None).expect("AnalyzeBpm");
    assert!(
        bpm.bpm > 60.0 && bpm.bpm < 240.0,
        "expected finite BPM detection, got {:?}",
        bpm
    );

    // 3. Single loudness + waveformPeaks base64 decode
    let loudness = engine
        .analyze_loudness(&wav_str, &LoudnessAnalysisOptions::default())
        .expect("AnalyzeLoudness");
    assert!(loudness.is_valid_measurement());
    assert!(loudness.integrated_lufs < 0.0 && loudness.integrated_lufs > -40.0);
    assert!(loudness.true_peak_db < 0.0);
    if let Some(peaks_b64) = &loudness.waveform_peaks {
        let decoded = decode_waveform_peaks_base64(peaks_b64).expect("valid waveformPeaks base64");
        assert!(!decoded.is_empty());
    }

    // 4. Group loudness (album mode)
    let group = engine
        .analyze_loudness_group(&LoudnessAnalysisOptions {
            segments: Some(vec![tae::LoudnessSegment {
                source: wav_str.clone(),
                start_seconds: None,
                end_seconds: None,
            }]),
            album: Some(true),
            ..Default::default()
        })
        .expect("AnalyzeLoudness album batch");
    assert_eq!(group.tracks.len(), 1);
    assert!(group.album.is_some());

    // 5. RenderPcmSegment to WAV output
    let seg_out = tmp.path().join("segment.wav");
    Engine::render_pcm_segment_to_file(&wav_str, &seg_out, 1.0, 3.0, 0.0)
        .expect("RenderPcmSegment");
    assert!(std::fs::metadata(&seg_out).unwrap().len() > 44);

    // 6. Custom V2 InputProvider reading entirely from Rust memory
    let mem_bytes: Arc<[u8]> = Arc::from(build_synthetic_wav_bytes(11, 44_100));
    engine
        .set_input_provider(Some(Arc::new(MockMemoryProvider {
            wav_bytes: mem_bytes,
        })))
        .expect("SetInputProviderV2");
    let mem_meta = engine
        .metadata("memory://synthetic.wav")
        .expect("GetMetadata over custom InputProviderV2");
    assert_eq!(mem_meta.sample_rate, 44_100);
    assert_eq!(mem_meta.channels, 2);
}

#[test]
fn dsp_orchestrator_revision_ack_preservation_and_audition_calibration() {
    let tmp = TempDirGuard::new("dsp_audition");
    let wav_path = tmp.path().join("audition_ref.wav");
    write_synthetic_wav(&wav_path, 14, 44_100);
    let wav_str = wav_path.to_string_lossy().into_owned();

    let engine = Engine::new().unwrap();
    let catalog = Arc::new(Vst3CatalogService::default());
    let orch = Arc::new(DspOrchestrator::new(engine.clone(), catalog));

    let eq_node = DspNode {
        extra: Default::default(),
        id: "eq-main".into(),
        node_type: DspNodeType::Equalizer,
        enabled: true,
        bypassed: false,
        params: serde_json::from_value(serde_json::json!({
            "bands": [
                { "frequency": 220.0, "gain": 4.0, "q": 1.4, "filterType": "peak", "enabled": true }
            ]
        }))
        .unwrap(),
        label: Some("Warm Boost".into()),
    };
    let dyn_eq_node = DspNode {
        extra: Default::default(),
        id: "dyneq-main".into(),
        node_type: DspNodeType::DynamicEq,
        enabled: true,
        bypassed: false,
        params: serde_json::from_value(serde_json::json!({
            "bands": [
                { "frequency": 3000.0, "gainDb": -2.0, "q": 1.5, "thresholdDb": -18.0, "ratio": 2.0, "rangeDb": -3.0, "attackMs": 10.0, "releaseMs": 100.0, "enabled": true }
            ]
        }))
        .unwrap(),
        label: None,
    };
    let limiter_node = DspNode {
        extra: Default::default(),
        id: "lim-main".into(),
        node_type: DspNodeType::Limiter,
        enabled: true,
        bypassed: false,
        params: serde_json::from_value(serde_json::json!({ "ceilingDb": -0.5 })).unwrap(),
        label: None,
    };
    let meter_node = DspNode {
        extra: Default::default(),
        id: "meter-main".into(),
        node_type: DspNodeType::LoudnessMeter,
        enabled: true,
        bypassed: false,
        params: serde_json::Map::new(),
        label: None,
    };
    let stereo_node = DspNode {
        extra: Default::default(),
        id: "stereo-main".into(),
        node_type: DspNodeType::StereoField,
        enabled: true,
        bypassed: false,
        params: serde_json::from_value(serde_json::json!({ "width": 1.15 })).unwrap(),
        label: None,
    };

    orch.set_active_scene_id(Some("m1-live-scene".into()));
    let graph = DspGraphConfig {
        version: 1,
        enabled: true,
        bypass_all: false,
        nodes: vec![eq_node, dyn_eq_node, limiter_node, meter_node, stereo_node],
        output_stage: OutputStageConfig {
            target_sample_rate: TargetSampleRate::Hz(48_000),
            target_sample_rate_mode: TargetSampleRateMode::Fixed,
            resampler_phase: ResampleFilter::Minimum,
            dither: DitherMode::Tpdf,
            headroom_enabled: true,
            headroom_gain_db: -3.0,
            ..Default::default()
        },
        audition_transition: false,
    };
    let proc_cfg = AudioProcessingSettings {
        dsp_enabled: true,
        eq_enabled: true,
        fft_enabled: true,
        ..Default::default()
    };

    let status = orch
        .apply_state(proc_cfg.clone(), graph.clone(), true)
        .expect("ApplyDspState revision ACK");
    assert!(status.revision >= 1);
    assert_eq!(status.compile_state, "ready");
    assert_eq!(status.active_scene_id.as_deref(), Some("m1-live-scene"));
    assert!(
        status
            .nodes
            .iter()
            .any(|n| n.node_type == "dynamicequalizer" && n.enabled),
        "expected dynamicEqualizer parsed by C++, got {:?}",
        status.nodes
    );
    assert!(
        status
            .nodes
            .iter()
            .any(|n| n.node_type == "truepeaklimiter" && n.enabled),
        "expected truePeakLimiter parsed by C++, got {:?}",
        status.nodes
    );
    assert!(
        status
            .nodes
            .iter()
            .any(|n| n.node_type == "meter" && n.enabled),
        "expected meter parsed by C++, got {:?}",
        status.nodes
    );
    assert_eq!(status.output_stage.resampler_phase, "minimum");
    assert_eq!(status.output_stage.dither, "tpdf");
    assert_eq!(status.output_stage.target_sample_rate, Some(48_000));
    assert!(status.output_stage.headroom_enabled);

    // Classic processing update must preserve `stereoField` node & `outputStage`.
    let classic_status = orch
        .apply_classic_processing(
            AudioProcessingSettings {
                crossfeed_enabled: true,
                crossfeed_strength: 0.4,
                ..proc_cfg.clone()
            },
            true,
        )
        .expect("classic update preserving graph");
    assert_eq!(classic_status.output_stage.resampler_phase, "minimum");
    assert_eq!(classic_status.output_stage.dither, "tpdf");
    assert!(
        orch.graph()
            .nodes
            .iter()
            .any(|n| n.node_type == DspNodeType::StereoField)
    );

    // Direct mode bypasses all C++ DSP nodes (`processing.dspEnabled = false`) while keeping `fftEnabled`.
    let direct_status = orch
        .apply_state(
            AudioProcessingSettings {
                direct_mode: true,
                fft_enabled: true,
                ..proc_cfg.clone()
            },
            orch.graph(),
            true,
        )
        .expect("directMode apply");
    assert!(direct_status.nodes.iter().all(|n| !n.enabled && n.bypassed));
    assert!(orch.processing().fft_enabled);

    // Equal-loudness A/B Audition 4-pass calibration (requires EQ-only + native OutputStage).
    let audition_graph = DspGraphConfig {
        version: 2,
        enabled: true,
        bypass_all: false,
        nodes: vec![DspNode {
            extra: Default::default(),
            id: "eq-main".into(),
            node_type: DspNodeType::Equalizer,
            enabled: true,
            bypassed: false,
            params: serde_json::from_value(serde_json::json!({
                "mode": "parametric",
                "preampDb": 0.0,
                "bands": [
                    { "frequency": 120.0, "gain": 3.5, "q": 1.2, "filterType": "peak", "enabled": true },
                    { "frequency": 4000.0, "gain": 2.0, "q": 1.4, "filterType": "peak", "enabled": true }
                ]
            }))
            .unwrap(),
            label: None,
        }],
        output_stage: OutputStageConfig::default(),
        audition_transition: false,
    };
    let analysis_engine = Engine::new().unwrap();
    let audition = DspAuditionManager::new(Arc::clone(&orch), analysis_engine);
    let audit_status = audition
        .measure_and_calibrate(&wav_str, 0.0, 12.0, proc_cfg, audition_graph, 60)
        .expect("4-pass equal-loudness calibration");
    assert!(audit_status.active);
    assert!(
        audit_status.calibrated,
        "expected calibrated, got {audit_status:?}"
    );
    assert!(audit_status.residual_error_lu <= AUDITION_TOLERANCE_LU);
    assert!(audit_status.wet_true_peak_db <= AUDITION_MAX_TRUE_PEAK_DB);

    let branch_a = audition.select(AuditionBranch::A).unwrap();
    assert_eq!(branch_a.branch, AuditionBranch::A);
    let branch_b = audition.select(AuditionBranch::B).unwrap();
    assert_eq!(branch_b.branch, AuditionBranch::B);
    let ended = audition.end(false).unwrap();
    assert!(!ended.active);
}

#[test]
fn visualization_tap_output_router_and_analysis_pool_work_end_to_end() {
    let tmp = TempDirGuard::new("pool_router");
    let wav_path = tmp.path().join("batch_track.wav");
    write_synthetic_wav(&wav_path, 11, 44_100);
    let wav_str = wav_path.to_string_lossy().into_owned();

    let engine = Engine::new().unwrap();

    // 1. Visualization tap ref-counted leases
    let tap = VisualizationTap::new(engine.clone());
    assert_eq!(tap.demand_count(), 0);
    {
        let _l1 = tap.acquire().unwrap();
        assert_eq!(tap.demand_count(), 1);
        {
            let _l2 = tap.acquire().unwrap();
            assert_eq!(tap.demand_count(), 2);
            let vis_opts = VisualizationOptions {
                spectrum_points: 32,
                waveform_points: 64,
                spectrogram_frames: 16,
                oscilloscope_points: 256,
                visualizer_bar_count: 16,
                visualizer_bar_mode: "peak".into(),
            };
            let vis = tap.capture(&vis_opts).unwrap();
            let _spec = tap.spectrum(64).unwrap();
            assert_eq!(vis.visualizer_bars.len(), 16);
            assert_eq!(vis.visualizer_bar_mode.as_deref(), Some("peak"));
            assert_eq!(vis.waveform.len(), 64);
            assert!(!vis.tap_status.is_empty());
        }
        assert_eq!(tap.demand_count(), 1);
    }
    assert_eq!(tap.demand_count(), 0);

    // 2. OutputRouter 8-step transaction on active Windows backend (`Auto` resolves concrete backend)
    // + verify nonexistent ASIO driver rejection preserves committed route.
    let router = OutputRouter::new(engine.clone());
    let outcome = router
        .apply_output_config(OutputConfig {
            output: OutputBackend::Auto,
            ..Default::default()
        })
        .expect("Auto backend 8-step route transaction");
    assert_ne!(outcome.committed_config.output, OutputBackend::Auto);
    let committed_backend = router.committed_config().output;

    let bad_asio = router.apply_output_config(OutputConfig {
        output: OutputBackend::Asio,
        device_id: "asio:DefinitelyMissingDriverForTest".into(),
        ..Default::default()
    });
    assert!(bad_asio.is_err());
    assert_eq!(router.committed_config().output, committed_backend);

    // 3. Analysis pool + Library batch + ReplayGain queue tag refresh
    let pool = Arc::new(AudioAnalysisPool::new(AnalysisPoolConfig {
        max_workers: 2,
        idle_timeout: Duration::from_secs(5),
        ..Default::default()
    }));
    let mgr = LoudnessAnalysisManager::new(Arc::clone(&pool));
    let single = mgr
        .analyze_track(
            "track-1",
            &wav_str,
            LoudnessAnalysisOptions::default(),
            AnalysisPriority::Interactive,
        )
        .expect("pooled loudness");
    assert!(single.is_valid_measurement());

    let lib_mgr = LibraryLoudnessManager::new(Arc::clone(&pool));
    let batch_res = lib_mgr
        .run_batch(
            "job-1",
            &[LoudnessInputGroup {
                id: "alb-1".into(),
                title: "Synthetic Album".into(),
                mode: LoudnessGroupMode::Album,
                tracks: vec![LoudnessInputTrack {
                    id: "t1".into(),
                    file_path: wav_str.clone(),
                    title: Some("Tone".into()),
                    cue_range: None,
                    sub_track: None,
                }],
            }],
            None,
        )
        .expect("batch library loudness");
    assert_eq!(batch_res.len(), 1);
    let gm = batch_res[0].measurement.as_ref().unwrap();

    let mut queue = vec![QueueItem {
        id: "t1".into(),
        source: wav_str.clone(),
        ..Default::default()
    }];
    let updated = refresh_queue_replay_gain_tags(&mut queue, |_| {
        Some((gm.tracks[0].clone(), gm.album.clone()))
    });
    assert_eq!(updated, 1);
    assert!(queue[0].replay_gain_track_db.is_some());
    assert!(queue[0].replay_gain_album_db.is_some());

    // 4. AutoMix pipeline smoke check against live DLL
    let id_res = engine.identify_automix_source(&wav_str, None).unwrap();
    assert!(!id_res.source_identity.is_empty());
    let opts = serde_json::json!({
        "sourceIdentity": id_res.source_identity,
        "sourceStartSeconds": 0.0,
        "sourceEndSeconds": 11.0,
        "rangeStartSeconds": 0.0,
    })
    .to_string();
    let analyzed = engine.analyze_automix(&wav_str, Some(&opts), None).unwrap();
    assert!(analyzed.features.ok && analyzed.features.available);

    let am_wav_path = tmp.path().join("automix_track.wav");
    write_synthetic_wav(&am_wav_path, 22, 44_100);
    let am_wav_str = am_wav_path.to_string_lossy().into_owned();
    router
        .apply_output_config(OutputConfig {
            output: OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        })
        .unwrap();
    engine.set_automix_mode("natural").unwrap();
    let q1 = QueueItem {
        id: "q1".into(),
        source: am_wav_str.clone(),
        duration_seconds: Some(22.0),
        ..Default::default()
    };
    let q2 = QueueItem {
        id: "q2".into(),
        source: am_wav_str.clone(),
        duration_seconds: Some(22.0),
        ..Default::default()
    };
    engine.load_queue(&[q1.clone(), q2.clone()], 0).unwrap();
    engine.play(&am_wav_str, 0.0).unwrap();
    let _ = engine.pull_bridge_audio(1024);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if engine.playback_info().is_ok_and(|p| p.preload_ready) {
            break;
        }
        let _ = engine.pull_bridge_audio(512);
        std::thread::sleep(Duration::from_millis(20));
    }

    let automix = TwilightAutoMixCoordinator::new(engine.clone(), Arc::clone(&pool), None);
    let plan = automix
        .prepare_transition(AutoMixMode::SmartTransition, &q1, &q2, false)
        .expect("AutoMix 8-stage pipeline");
    assert!(plan.current_features.ok && plan.current_features.available);
    assert!(plan.selection.ok && plan.plan_id > 0);
    assert!(!plan.selection.strategy.is_empty());

    let _ = engine.stop();
    pool.shutdown();
}

#[test]
fn external_helper_binaries_pass_self_tests() {
    let dirs = vec![
        PathBuf::from("resources/audio-engine"),
        PathBuf::from("../../resources/audio-engine"),
    ];
    for bin in [ASIO_HELPER_EXE, VST3_SCANNER_EXE, VST3_HOST_EXE] {
        let res = run_helper_self_test(bin, &dirs, Duration::from_secs(10))
            .unwrap_or_else(|e| panic!("{bin} --self-test failed: {e}"));
        assert!(res.ok, "{bin} self-test returned not ok: {res:?}");
    }
}
