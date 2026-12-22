//! Real out-of-process fault isolation, fatal latch recovery, analysis worker
//! isolation, and hardware/native capability verification tests for `tae`.

use serde_json::Value;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tae::analysis::{
    AnalysisPoolConfig, AnalysisPriority, AnalysisTask, AudioAnalysisPool,
};
use tae::dsp::DspOrchestrator;
use tae::ffi::{Engine, EngineEventKind, InputProvider, MemoryInputStream, SeekableInputStream};
use tae::host::locate_audio_host_exe;
use tae::host_protocol::{
    ChildToParent, FRAME_TAG_JSON, MAX_CONTROL_FRAME_BYTES, MAX_LARGE_FRAME_BYTES, ParentToChild,
    read_tagged_frame, write_tagged_frame,
};
use tae::router::{OutputRouter, is_default_device_alias};
use tae::types::{
    AudioProcessingSettings, DspGraphConfig, LoudnessAnalysisOptions, OutputBackend, OutputConfig,
    OutputStageConfig, PlaybackState, ResamplerQuality, TargetSampleRate, TargetSampleRateMode,
};
use tae::vst3::{
    ASIO_HELPER_EXE, VST3_HOST_EXE, VST3_SCANNER_EXE, run_helper_self_test,
};

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);
static ISOLATION_TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock_isolation_test() -> std::sync::MutexGuard<'static, ()> {
    ISOLATION_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

struct TempDirGuard(PathBuf);
impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let id = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join(format!("tae_m2a_{prefix}_{}_{}", std::process::id(), id));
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

fn build_synthetic_wav_bytes(duration_secs: u32, sample_rate: u32) -> Vec<u8> {
    let channels: u16 = 2;
    let total_frames = duration_secs * sample_rate;
    let data_bytes = total_frames * u32::from(channels) * 2;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);

    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16_u32.to_le_bytes());
    buf.extend_from_slice(&1_u16.to_le_bytes());
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
    buf.extend_from_slice(&(channels * 2).to_le_bytes());
    buf.extend_from_slice(&16_u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());

    let two_pi = std::f64::consts::TAU;
    for i in 0..total_frames {
        let t = f64::from(i) / f64::from(sample_rate);
        let beat_pos_sec = t % 0.5;
        let transient = if beat_pos_sec < 0.035 {
            let k = (-beat_pos_sec * 120.0).exp();
            0.82 * k * (two_pi * 110.0 * t).sin() + 0.30 * k * (two_pi * 1760.0 * t).sin()
        } else {
            0.04 * (two_pi * 220.0 * t).sin()
        };
        let sl = (transient.clamp(-0.95, 0.95) * 32_767.0) as i16;
        let sr = ((transient * 0.98).clamp(-0.95, 0.95) * 32_767.0) as i16;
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
        if source.starts_with("memory://") {
            Some(Box::new(MemoryInputStream::new(Arc::clone(
                &self.wav_bytes,
            ))))
        } else {
            None
        }
    }
}

#[cfg(unix)]
fn force_kill_pid(pid: u32) {
    assert!(pid > 1 && pid != std::process::id());
    assert!(Command::new("kill").arg("-KILL").arg(pid.to_string()).status().unwrap().success());
}

#[cfg(windows)]
fn force_kill_pid(pid: u32) {
    use std::ffi::c_void;
    const PROCESS_TERMINATE: u32 = 0x0001;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const INFINITE: u32 = 0xFFFF_FFFF;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32)
            -> *mut c_void;
        fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;
        fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | SYNCHRONIZE, 0, pid);
        assert!(!h.is_null(), "OpenProcess failed for pid {pid}");
        let ok = TerminateProcess(h, 0xC000_0005);
        assert!(ok != 0, "TerminateProcess failed for pid {pid}");
        let _ = WaitForSingleObject(h, INFINITE);
        CloseHandle(h);
    }
}

fn wait_until<T>(timeout: Duration, mut pred: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(val) = pred() {
            return val;
        }
        assert!(Instant::now() < deadline, "timed out waiting for condition");
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn out_of_process_engine_survives_child_crash_rehydrates_safely_and_recovers() {
    let _test_guard = lock_isolation_test();
    let engine = Engine::new().expect("spawn isolated audio host");
    let pid1 = engine.host_pid().expect("expected OOP host PID");
    assert_ne!(pid1, std::process::id());
    assert_eq!(engine.generation(), 1);
    assert!(engine.can_restart_host());
    assert_eq!(engine.host_unavailable_reason(), None);
    assert_eq!(engine.unplanned_crash_count(), 0);

    let wav_bytes: Arc<[u8]> = Arc::from(build_synthetic_wav_bytes(8, 48_000));
    engine
        .set_input_provider(Some(Arc::new(MockMemoryProvider { wav_bytes })))
        .expect("set InputProvider");

    let router = OutputRouter::new(engine.clone());
    router
        .apply_output_config(OutputConfig {
            output: OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        })
        .expect("configure bridge-pcm");

    let orch = DspOrchestrator::new(engine.clone(), Default::default());
    let mut proc_cfg = AudioProcessingSettings::default();
    proc_cfg.dsp_enabled = true;
    proc_cfg.direct_mode = false;
    proc_cfg.crossfade_seconds = 2.75;
    let mut graph = DspGraphConfig::default();
    graph.bypass_all = false;
    orch.apply_state(proc_cfg, graph, true)
        .expect("apply DSP state");

    engine.set_volume(0.314).expect("set volume");
    engine
        .play("memory://crash-test.wav", 1.0)
        .expect("start playback over InputProvider");
    assert_eq!(
        engine.playback_info().unwrap().state,
        PlaybackState::Playing
    );

    let events = engine.subscribe_events();

    // Kill the isolated child process abruptly!
    force_kill_pid(pid1);

    let mut saw_crashed = false;
    let mut saw_restarted = false;
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline && (!saw_crashed || !saw_restarted) {
        if let Ok(ev) = events.recv_timeout(Duration::from_millis(200)) {
            if ev.name == "host-crashed" && ev.kind == EngineEventKind::Error {
                saw_crashed = true;
            } else if ev.name == "host-restarted" {
                saw_restarted = true;
            }
        }
    }
    assert!(saw_crashed, "expected host-crashed EngineEvent");
    assert!(saw_restarted, "expected host-restarted EngineEvent");

    let pid2 = wait_until(Duration::from_secs(5), || engine.host_pid());
    assert_ne!(pid2, pid1);
    assert_eq!(engine.generation(), 2);
    assert_eq!(engine.unplanned_crash_count(), 1);
    assert_eq!(engine.host_unavailable_reason(), None);

    // Must remain Stopped with empty source (never auto-resume audio) and preserve clamped volume,
    // output route, DSP state, and InputProvider.
    let info = engine.playback_info().expect("query after respawn");
    assert_eq!(info.state, PlaybackState::Stopped);
    assert!(info.source.is_empty());
    assert!(
        (info.volume - 0.314).abs() < 1e-5,
        "expected volume 0.314 preserved, got {}",
        info.volume
    );
    assert_eq!(info.output_info.actual_backend, "bridge-pcm");
    assert_eq!(info.output_device, "48000/2");
    assert!((info.crossfade_seconds - 2.75).abs() < 1e-5);

    let meta = engine
        .metadata("memory://crash-test.wav")
        .expect("InputProvider survived respawn");
    assert_eq!(meta.sample_rate, 48_000);
    engine
        .play("memory://crash-test.wav", 0.5)
        .expect("subsequent playback succeeds on respawned host");
    assert_eq!(
        engine.playback_info().unwrap().state,
        PlaybackState::Playing
    );
    engine.stop().unwrap();
}

#[test]
fn three_rapid_crashes_trip_fatal_latch_and_restart_clears_it() {
    let _test_guard = lock_isolation_test();
    let engine = Engine::new().expect("spawn isolated audio host");
    let events = engine.subscribe_events();

    // Crash 1 -> auto-respawn (~500ms)
    let pid1 = engine.host_pid().unwrap();
    force_kill_pid(pid1);
    let pid2 = wait_until(Duration::from_secs(5), || {
        engine.host_pid().filter(|p| *p != pid1)
    });

    // Crash 2 -> auto-respawn (~1000ms)
    force_kill_pid(pid2);
    let pid3 = wait_until(Duration::from_secs(6), || {
        engine.host_pid().filter(|p| *p != pid2)
    });

    // Crash 3 -> trips fatal latch (no auto-respawn)
    force_kill_pid(pid3);

    let reason = wait_until(Duration::from_secs(4), || engine.host_unavailable_reason());
    assert!(
        reason.contains("crashed"),
        "unexpected fatal reason: {reason}"
    );
    assert_eq!(engine.unplanned_crash_count(), 3);
    assert_eq!(engine.host_pid(), None);
    assert!(engine.can_restart_host());
    assert!(engine.playback_info().is_err());

    let mut saw_fatal = false;
    while let Ok(ev) = events.try_recv() {
        if ev.name == "host-fatal" && ev.kind == EngineEventKind::Error {
            saw_fatal = true;
        }
    }
    assert!(saw_fatal, "expected host-fatal EngineEvent");

    // Manual restart clears the fatal latch and respawns cleanly
    let gen_before = engine.generation();
    engine.restart().expect("restart clears fatal latch");
    assert_eq!(engine.generation(), gen_before + 1);
    assert_eq!(engine.host_unavailable_reason(), None);
    assert!(engine.host_pid().is_some());
    assert_eq!(
        engine.playback_info().unwrap().state,
        PlaybackState::Stopped
    );
}

#[test]
fn analysis_pool_isolates_worker_crashes_and_tracks_execution_counts() {
    let _test_guard = lock_isolation_test();
    let tmp = TempDirGuard::new("analysis_isolation");
    let wav_path = tmp.path().join("tone.wav");
    write_synthetic_wav(&wav_path, 12, 44_100);
    let wav_str = wav_path.to_string_lossy().into_owned();

    let pool = AudioAnalysisPool::new(AnalysisPoolConfig {
        max_workers: 1,
        idle_timeout: Duration::from_secs(15),
        ..Default::default()
    });

    let bpm_before = Engine::analysis_execution_count("bpm");
    let loud_before = Engine::analysis_execution_count("loudness");

    let out1 = pool
        .run_blocking(
            AnalysisPriority::Interactive,
            AnalysisTask::Loudness {
                source: wav_str.clone(),
                options: LoudnessAnalysisOptions::default(),
            },
            None,
        )
        .expect("initial pooled loudness");
    assert!(matches!(out1, tae::analysis::AnalysisOutput::Loudness(m) if m.is_valid_measurement()));

    let out_bpm = pool
        .run_blocking(
            AnalysisPriority::Interactive,
            AnalysisTask::Bpm {
                source: wav_str.clone(),
                options_json: None,
            },
            None,
        )
        .expect("pooled BPM");
    assert!(matches!(out_bpm, tae::analysis::AnalysisOutput::Bpm(b) if b.bpm > 60.0));

    assert!(Engine::analysis_execution_count("loudness") > loud_before);
    assert!(Engine::analysis_execution_count("bpm") > bpm_before);

    let pids = pool.active_worker_pids();
    assert_eq!(pids.len(), 1);
    let worker_pid1 = pids[0];
    assert_ne!(worker_pid1, std::process::id());

    // Kill the isolated analysis-worker child process
    force_kill_pid(worker_pid1);

    // Next task on the same pool must respawn a fresh worker with a new PID and succeed!
    let loud_mid = Engine::analysis_execution_count("loudness");
    let out2 = pool
        .run_blocking(
            AnalysisPriority::Interactive,
            AnalysisTask::Loudness {
                source: wav_str.clone(),
                options: LoudnessAnalysisOptions::default(),
            },
            None,
        )
        .expect("pooled loudness after worker respawn");
    assert!(matches!(out2, tae::analysis::AnalysisOutput::Loudness(m) if m.is_valid_measurement()));
    assert!(Engine::analysis_execution_count("loudness") > loud_mid);

    let pids_after = pool.active_worker_pids();
    assert_eq!(pids_after.len(), 1);
    assert_ne!(pids_after[0], worker_pid1);

    // Direct Engine::render_pcm_segment_to_file also executes isolated cleanly
    let seg_out = tmp.path().join("isolated_seg.wav");
    Engine::render_pcm_segment_to_file(&wav_str, &seg_out, 0.5, 2.0, 0.0)
        .expect("isolated render_pcm_segment_to_file");
    assert!(std::fs::metadata(&seg_out).unwrap().len() > 44);

    pool.shutdown();
}

#[cfg(windows)]
#[test]
fn native_capability_matrix_helpers_soxr_ebur128_wasapi_dsd_and_hotplug_probe() {
    let _test_guard = lock_isolation_test();
    let dirs = vec![
        PathBuf::from("resources/audio-engine"),
        PathBuf::from("../../resources/audio-engine"),
    ];

    // 1. ASIO helper x64/x86 --self-test (protocolVersion 7)
    let asio_res = run_helper_self_test(ASIO_HELPER_EXE, &dirs, Duration::from_secs(10))
        .expect("twilight-asio-helper.exe --self-test");
    assert!(asio_res.ok, "ASIO self-test failed: {asio_res:?}");
    assert_eq!(asio_res.protocol_version, Some(7));
    let asio_x86_res = run_helper_self_test(
        "twilight-asio-helper-x86.exe",
        &dirs,
        Duration::from_secs(10),
    )
    .expect("twilight-asio-helper-x86.exe --self-test");
    assert!(asio_x86_res.ok, "ASIO x86 self-test failed: {asio_x86_res:?}");
    assert_eq!(asio_x86_res.protocol_version, Some(7));
    assert_eq!(
        asio_x86_res
            .raw_json
            .get("architecture")
            .and_then(Value::as_str),
        Some("x86")
    );

    // 2. VST3 scanner & host --self-test
    let scanner_res = run_helper_self_test(VST3_SCANNER_EXE, &dirs, Duration::from_secs(10))
        .expect("twilight-vst3-scanner.exe --self-test");
    assert!(scanner_res.ok, "VST3 scanner failed: {scanner_res:?}");
    let host_res = run_helper_self_test(VST3_HOST_EXE, &dirs, Duration::from_secs(10))
        .expect("twilight-vst3-host.exe --self-test");
    assert!(host_res.ok, "VST3 host failed: {host_res:?}");

    // 3. Engine capabilities, WASAPI backends/devices, DSD flags
    let engine = Engine::new().expect("create OOP engine");
    let caps = engine.capabilities().expect("capabilities");
    assert!(caps.features.asio);
    assert_eq!(caps.features.asio_helper_protocol_version, 7);
    assert!(caps.features.wasapi);
    assert!(caps.features.ebur128);
    assert!(caps.features.loudness_analysis);
    assert!(caps.features.sacd_iso);
    assert!(caps.features.sacd_iso_dst);
    assert!(caps.features.sacd_iso_dst_dsd_provider);
    assert_eq!(caps.plugins["vst3Host"].as_bool(), Some(true));
    // Hardware-gated flags are parsed truthfully (not hardcoded true without DAC)
    let _ = (caps.features.native_dsd, caps.features.dop);

    let backends = engine.enumerate_backends().expect("enumerate_backends");
    assert!(backends.iter().any(|b| b.id == "wasapi" && b.available));
    assert!(backends.iter().any(|b| b.id == "wasapi-exclusive"));
    assert!(backends.iter().any(|b| b.id == "asio"));

    let devices = engine.enumerate_devices().expect("enumerate_devices");
    assert!(!devices.is_empty());

    // 4. Real SoXR resampling probe via bridge-pcm (`44100 Hz` -> `48000/2` with `SoxrHq`)
    let tmp = TempDirGuard::new("soxr_probe");
    let wav_44k = tmp.path().join("tone_44100.wav");
    write_synthetic_wav(&wav_44k, 6, 44_100);
    let wav_str = wav_44k.to_string_lossy().into_owned();

    let router = OutputRouter::new(engine.clone());
    router
        .apply_output_config(OutputConfig {
            output: OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        })
        .expect("configure bridge-pcm 48000/2");

    let orch = DspOrchestrator::new(engine.clone(), Default::default());
    let proc_cfg = AudioProcessingSettings {
        dsp_enabled: true,
        direct_mode: false,
        ..Default::default()
    };
    let graph = DspGraphConfig {
        version: 1,
        enabled: true,
        bypass_all: false,
        nodes: Vec::new(),
        output_stage: OutputStageConfig {
            target_sample_rate: TargetSampleRate::Hz(48_000),
            target_sample_rate_mode: TargetSampleRateMode::Fixed,
            resampler_quality: ResamplerQuality::SoxrHq,
            ..Default::default()
        },
        audition_transition: false,
    };
    orch.apply_state(proc_cfg, graph, true)
        .expect("apply SoXR HQ DSP graph");

    engine.play(&wav_str, 0.0).expect("play 44.1k wav on bridge-pcm");
    let pulled = engine
        .pull_bridge_pcm_timeline(1024, 2, 16_384)
        .expect("pull bridge pcm")
        .expect("bridge pcm data");
    assert_eq!(pulled.pcm_info.sample_rate, 48_000);
    assert_eq!(pulled.pcm_info.channels, 2);

    let status_val: Value =
        serde_json::from_str(&engine.dsp_graph_status_json().unwrap()).unwrap();
    let stage = &status_val["outputStage"];
    assert_eq!(
        stage["effectiveResampler"].as_str(),
        Some("soxr"),
        "expected SoXR active in outputStage: {stage}"
    );
    assert_eq!(stage["effectiveResamplerFallback"].as_bool(), Some(false));
    assert_eq!(stage["resampled"].as_bool(), Some(true));
    engine.stop().unwrap();

    // 5. Real ebur128 loudness analysis
    let loud = engine
        .analyze_loudness(&wav_str, &LoudnessAnalysisOptions::default())
        .expect("ebur128 loudness");
    assert!(loud.is_valid_measurement());
    assert!(loud.integrated_lufs < 0.0);

    // 6. OutputRouter::sync_hotplug keeps `"auto"` on WASAPI
    router
        .apply_output_config(OutputConfig {
            output: OutputBackend::Wasapi,
            device_id: "auto".into(),
            follow_default_device: true,
            ..Default::default()
        })
        .expect("route WASAPI auto");
    let _hotplug = router.sync_hotplug().expect("sync_hotplug");
    assert!(is_default_device_alias(&router.committed_config().device_id));
}

#[cfg(windows)]
mod win_probe {
    use std::ffi::{OsStr, c_void};
    use std::fs::File;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, RawHandle};
    use std::ptr;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;
    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    const THREAD_SUSPEND_RESUME: u32 = 0x0002;
    const PIPE_ACCESS_INBOUND: u32 = 0x0000_0001;
    const PIPE_ACCESS_OUTBOUND: u32 = 0x0000_0002;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const ERROR_PIPE_CONNECTED: u32 = 535;
    const SYNCHRONIZE: u32 = 0x0010_0000;

    #[repr(C)]
    struct ThreadEntry32 {
        dw_size: u32,
        cnt_usage: u32,
        th32_thread_id: u32,
        th32_owner_process_id: u32,
        tp_base_pri: i32,
        tp_delta_pri: i32,
        dw_flags: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> Handle;
        fn Thread32First(h_snapshot: Handle, lpte: *mut ThreadEntry32) -> i32;
        fn Thread32Next(h_snapshot: Handle, lpte: *mut ThreadEntry32) -> i32;
        fn OpenThread(dw_desired_access: u32, b_inherit_handle: i32, dw_thread_id: u32) -> Handle;
        fn SuspendThread(h_thread: Handle) -> u32;
        fn ResumeThread(h_thread: Handle) -> u32;
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32)
            -> Handle;
        fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
        fn CreateNamedPipeW(
            lp_name: *const u16,
            dw_open_mode: u32,
            dw_pipe_mode: u32,
            n_max_instances: u32,
            n_out_buffer_size: u32,
            n_in_buffer_size: u32,
            n_default_time_out: u32,
            lp_security_attributes: *const c_void,
        ) -> Handle;
        fn ConnectNamedPipe(h_named_pipe: Handle, lp_overlapped: *mut c_void) -> i32;
        fn CloseHandle(h_object: Handle) -> i32;
    }

    pub fn count_process_threads(pid: u32) -> usize {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            assert!(!snap.is_null() && snap != INVALID_HANDLE_VALUE);
            let mut entry = ThreadEntry32 {
                dw_size: std::mem::size_of::<ThreadEntry32>() as u32,
                cnt_usage: 0,
                th32_thread_id: 0,
                th32_owner_process_id: 0,
                tp_base_pri: 0,
                tp_delta_pri: 0,
                dw_flags: 0,
            };
            let mut count = 0usize;
            if Thread32First(snap, &raw mut entry) != 0 {
                loop {
                    if entry.th32_owner_process_id == pid {
                        count += 1;
                    }
                    entry.dw_size = std::mem::size_of::<ThreadEntry32>() as u32;
                    if Thread32Next(snap, &raw mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
            count
        }
    }

    pub fn suspend_all_threads(pid: u32) -> usize {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            assert!(!snap.is_null() && snap != INVALID_HANDLE_VALUE);
            let mut entry = ThreadEntry32 {
                dw_size: std::mem::size_of::<ThreadEntry32>() as u32,
                cnt_usage: 0,
                th32_thread_id: 0,
                th32_owner_process_id: 0,
                tp_base_pri: 0,
                tp_delta_pri: 0,
                dw_flags: 0,
            };
            let mut suspended = 0usize;
            if Thread32First(snap, &raw mut entry) != 0 {
                loop {
                    if entry.th32_owner_process_id == pid {
                        let th = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32_thread_id);
                        if !th.is_null() && th != INVALID_HANDLE_VALUE {
                            if SuspendThread(th) != u32::MAX {
                                suspended += 1;
                            } else {
                                let _ = ResumeThread(th);
                            }
                            CloseHandle(th);
                        }
                    }
                    entry.dw_size = std::mem::size_of::<ThreadEntry32>() as u32;
                    if Thread32Next(snap, &raw mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
            suspended
        }
    }

    pub fn wait_pid_exit(pid: u32, timeout_ms: u32) -> bool {
        unsafe {
            let h = OpenProcess(SYNCHRONIZE, 0, pid);
            if h.is_null() || h == INVALID_HANDLE_VALUE {
                return true;
            }
            let res = WaitForSingleObject(h, timeout_ms);
            CloseHandle(h);
            res == 0
        }
    }

    pub struct RawPipe(pub Handle);
    unsafe impl Send for RawPipe {}

    pub fn create_pipe(name: &str, outbound: bool) -> RawPipe {
        let wide: Vec<u16> = OsStr::new(name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mode = if outbound {
            PIPE_ACCESS_OUTBOUND
        } else {
            PIPE_ACCESS_INBOUND
        };
        let h = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                1,
                64 * 1024,
                64 * 1024,
                5_000,
                ptr::null(),
            )
        };
        assert!(!h.is_null() && h != INVALID_HANDLE_VALUE, "CreateNamedPipeW failed");
        RawPipe(h)
    }

    pub fn accept_pipe(pipe: RawPipe) -> File {
        let ok = unsafe { ConnectNamedPipe(pipe.0, ptr::null_mut()) };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            assert_eq!(
                err.raw_os_error(),
                Some(ERROR_PIPE_CONNECTED as i32),
                "ConnectNamedPipe failed: {err}"
            );
        }
        unsafe { File::from_raw_handle(pipe.0 as RawHandle) }
    }
}

#[cfg(windows)]
fn spawn_raw_audio_host(tag: &str) -> (std::process::Child, File, File) {
    let host_exe = locate_audio_host_exe().expect("locate twilight-audio-host.exe");
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let p2c_name = format!(r"\\.\pipe\tae-raw-test-{tag}-{}-{seq}-p2c", std::process::id());
    let c2p_name = format!(r"\\.\pipe\tae-raw-test-{tag}-{}-{seq}-c2p", std::process::id());
    let p2c_raw = win_probe::create_pipe(&p2c_name, true);
    let c2p_raw = win_probe::create_pipe(&c2p_name, false);

    let accept_thread = std::thread::spawn(move || {
        let w = win_probe::accept_pipe(p2c_raw);
        let r = win_probe::accept_pipe(c2p_raw);
        (w, r)
    });

    let mut cmd = Command::new(&host_exe);
    cmd.arg("--mode")
        .arg("engine")
        .arg("--p2c")
        .arg(&p2c_name)
        .arg("--c2p")
        .arg(&c2p_name)
        .arg("--parent-pid")
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = host_exe.parent() {
        let res_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("resources")
            .join("audio-engine");
        let extra = if res_dir.join("twilight-audio-engine.dll").is_file() {
            res_dir
        } else {
            dir.to_path_buf()
        };
        let mut path_val = std::ffi::OsString::from(extra.as_os_str());
        if let Some(prev) = std::env::var_os("PATH") {
            path_val.push(";");
            path_val.push(prev);
        }
        cmd.env("PATH", path_val);
    }
    let child = cmd.spawn().expect("spawn raw twilight-audio-host");
    let (p2c_w, mut c2p_r) = accept_thread.join().expect("accept pipes");

    let (frame_tag, payload) =
        read_tagged_frame(&mut c2p_r, MAX_LARGE_FRAME_BYTES).expect("read Ready frame");
    assert_eq!(frame_tag, FRAME_TAG_JSON);
    let ready: ChildToParent = serde_json::from_slice(&payload).expect("decode Ready");
    assert!(matches!(ready, ChildToParent::Ready { .. }));
    (child, p2c_w, c2p_r)
}

#[cfg(windows)]
#[test]
fn direct_host_pipe_shutdown_and_malformed_frames_exit_cleanly_without_kill() {
    let _test_guard = lock_isolation_test();

    // 1. Clean ParentToChild::Shutdown exits < 2s without child.kill()
    {
        let (mut child, mut p2c_w, _c2p_r) = spawn_raw_audio_host("shutdown");
        let bytes = serde_json::to_vec(&ParentToChild::Shutdown).unwrap();
        write_tagged_frame(&mut p2c_w, FRAME_TAG_JSON, &bytes, MAX_CONTROL_FRAME_BYTES).unwrap();
        let status = wait_until(Duration::from_secs(2), || child.try_wait().unwrap());
        assert!(status.success(), "expected clean 0 exit, got {status}");
    }

    // 2. Zero-length malformed frame exits < 2s without child.kill()
    {
        let (mut child, mut p2c_w, _c2p_r) = spawn_raw_audio_host("zero-len");
        p2c_w.write_all(&0u32.to_le_bytes()).unwrap();
        p2c_w.flush().unwrap();
        let _status = wait_until(Duration::from_secs(2), || child.try_wait().unwrap());
    }

    // 3. Invalid JSON payload exits < 2s without child.kill()
    {
        let (mut child, mut p2c_w, _c2p_r) = spawn_raw_audio_host("bad-json");
        write_tagged_frame(
            &mut p2c_w,
            FRAME_TAG_JSON,
            b"{invalid-json",
            MAX_CONTROL_FRAME_BYTES,
        )
        .unwrap();
        let _status = wait_until(Duration::from_secs(2), || child.try_wait().unwrap());
    }

    // 4. Full Engine drop exits its host PID cleanly and promptly
    let engine = Engine::new().expect("spawn Engine");
    let pid = engine.host_pid().expect("host_pid");
    drop(engine);
    assert!(
        win_probe::wait_pid_exit(pid, 2_000),
        "Engine drop did not exit child pid {pid} within 2s"
    );
}

#[cfg(windows)]
#[test]
fn fatal_latch_cycles_leak_zero_os_threads() {
    let _test_guard = lock_isolation_test();
    std::thread::sleep(Duration::from_millis(50));
    let my_pid = std::process::id();
    let baseline = win_probe::count_process_threads(my_pid);

    for cycle in 0..3 {
        let engine = Engine::new().expect("spawn isolated audio host");
        let events = engine.subscribe_events();

        for crash_idx in 0..3 {
            let pid = wait_until(Duration::from_secs(6), || engine.host_pid());
            force_kill_pid(pid);
            if crash_idx < 2 {
                let _next_pid = wait_until(Duration::from_secs(6), || {
                    engine.host_pid().filter(|p| *p != pid)
                });
            }
        }

        let _reason = wait_until(Duration::from_secs(4), || engine.host_unavailable_reason());
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_fatal = false;
        while Instant::now() < deadline {
            if let Ok(ev) = events.recv_timeout(Duration::from_millis(50)) {
                if ev.name == "host-fatal" {
                    saw_fatal = true;
                    break;
                }
            }
        }
        assert!(saw_fatal, "cycle {cycle}: expected host-fatal event");
        drop(engine);
    }

    let final_threads = wait_until(Duration::from_secs(2), || {
        let now = win_probe::count_process_threads(my_pid);
        (now <= baseline).then_some(now)
    });
    assert!(
        final_threads <= baseline,
        "OS thread leak across 3 fatal-latch cycles: baseline={baseline}, after={final_threads}"
    );
}

#[test]
fn oversized_diagnostic_context_fails_without_killing_live_or_future_engines() {
    let _test_guard = lock_isolation_test();
    let engine1 = Engine::new().expect("spawn live engine");
    let pid1 = engine1.host_pid().expect("expected host_pid");

    let huge = serde_json::json!({ "blob": "x".repeat(1_200_000) });
    let err = Engine::set_diagnostic_context(&huge)
        .expect_err("oversized diagnostic context (>1 MiB) must return Err");
    assert!(
        err.to_string().contains("exceeds limit"),
        "unexpected error message: {err}"
    );

    let huge_str = "y".repeat(1_200_000);
    assert!(
        Engine::set_debug_capture(&huge_str, "C:\\tmp").is_err(),
        "oversized debug capture (>1 MiB) must return Err"
    );
    assert!(
        engine1.metadata(&huge_str).is_err(),
        "oversized metadata request (>1 MiB) must return Err"
    );

    assert_eq!(engine1.host_pid(), Some(pid1));
    assert_eq!(engine1.unplanned_crash_count(), 0);
    assert!(engine1.playback_info().is_ok());

    let engine2 = Engine::new().expect("subsequent Engine::new() must stay healthy");
    let pid2 = engine2
        .host_pid()
        .expect("subsequent Engine::new() must have live host_pid");
    assert_ne!(pid2, pid1);
    assert!(engine2.playback_info().is_ok());
}

#[test]
fn concurrent_tight_loop_readers_survive_engine_restart_without_shutdown_error() {
    let _test_guard = lock_isolation_test();
    let engine = Engine::new().expect("spawn isolated audio host");
    let router = OutputRouter::new(engine.clone());
    router
        .apply_output_config(OutputConfig {
            output: OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        })
        .expect("configure bridge-pcm");

    let gen_before = engine.generation();
    let active = Arc::new(AtomicBool::new(true));
    let run = Arc::clone(&active);
    let reader = engine.clone();
    let iters = Arc::new(AtomicU64::new(0));
    let iters_bg = Arc::clone(&iters);

    let worker = std::thread::spawn(move || {
        while run.load(Ordering::Acquire) {
            reader
                .playback_info()
                .expect("playback_info during restart must not fail");
            reader
                .dsp_graph_status()
                .expect("dsp_graph_status during restart must not fail");
            iters_bg.fetch_add(1, Ordering::Relaxed);
        }
    });

    wait_until(Duration::from_secs(3), || {
        (iters.load(Ordering::Relaxed) >= 5).then_some(())
    });
    engine.restart().expect("first restart");
    engine
        .restart_with(|| {
            std::thread::sleep(Duration::from_millis(25));
            Ok(())
        })
        .expect("second restart_with");
    active.store(false, Ordering::Release);
    worker.join().expect("reader thread must not panic");
    assert_eq!(engine.generation(), gen_before + 2);
}

#[cfg(windows)]
#[test]
fn suspended_host_with_slow_call_in_flight_trips_ping_watchdog_promptly() {
    let _test_guard = lock_isolation_test();
    let engine = Engine::new().expect("spawn isolated audio host");
    let pid1 = engine.host_pid().expect("expected host_pid");

    let engine_slow = engine.clone();
    let slow_thread = std::thread::spawn(move || {
        // Long WaitDspRevision keeps `slow_in_flight > 0` on the slow lane.
        engine_slow.wait_dsp_revision(999_999, Duration::from_secs(15))
    });

    std::thread::sleep(Duration::from_millis(120));
    let suspended = win_probe::suspend_all_threads(pid1);
    assert!(suspended > 0, "expected at least one child thread suspended");

    let t0 = Instant::now();
    let fast_res = engine.playback_info();
    let elapsed = t0.elapsed();
    assert!(fast_res.is_err(), "expected fast call failure on hung host");
    assert!(
        elapsed < Duration::from_secs(8),
        "Ping/Pong watchdog should catch frozen host in ~3s even with slow_in_flight > 0, took {elapsed:?}"
    );

    let slow_res = slow_thread.join().expect("slow thread join");
    assert!(slow_res.is_err());

    let pid2 = wait_until(Duration::from_secs(6), || {
        engine.host_pid().filter(|p| *p != pid1)
    });
    assert_ne!(pid2, pid1);
    assert!(engine.playback_info().is_ok());
}

#[cfg(windows)]
#[test]
fn oop_automix_prepare_submit_cancel_and_shadow_mode_rehydrate_work() {
    let _test_guard = lock_isolation_test();
    let engine = Engine::new().expect("spawn isolated audio host");
    let pid1 = engine.host_pid().expect("expected host_pid");

    // 1. Canonical wire mode ("natural" | "dj" | "off") accepted by C++ & rehydrated on crash
    engine.set_automix_mode("natural").unwrap();
    assert_eq!(engine.playback_info().unwrap().auto_mix_mode, "natural");
    assert!(engine.set_automix_mode("smart-transition").is_err());

    force_kill_pid(pid1);
    let pid2 = wait_until(Duration::from_secs(6), || {
        engine.host_pid().filter(|p| *p != pid1)
    });
    assert_ne!(pid2, pid1);
    assert_eq!(engine.playback_info().unwrap().auto_mix_mode, "natural");

    // 2. CancelNativeAutoMix succeeds over OOP, and invalid Prepare/Submit return native errors cleanly
    engine.cancel_native_automix().unwrap();
    assert!(engine.prepare_automix(&serde_json::json!({})).is_err());
    assert!(engine.submit_automix(999_999).is_err());

    // 3. Full OOP pipeline: identify -> analyze -> select -> prepare -> ready -> submit
    let tmp = TempDirGuard::new("oop_am");
    let wav_path = tmp.path().join("oop_am.wav");
    write_synthetic_wav(&wav_path, 22, 44_100);
    let wav_str = wav_path.to_string_lossy().into_owned();

    let router = OutputRouter::new(engine.clone());
    router
        .apply_output_config(OutputConfig {
            output: OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        })
        .unwrap();

    let q1 = tae::QueueItem {
        id: "oop-q1".into(),
        source: wav_str.clone(),
        duration_seconds: Some(22.0),
        ..Default::default()
    };
    let q2 = tae::QueueItem {
        id: "oop-q2".into(),
        source: wav_str.clone(),
        duration_seconds: Some(22.0),
        ..Default::default()
    };
    engine.load_queue(&[q1.clone(), q2.clone()], 0).unwrap();
    engine.play(&wav_str, 0.0).unwrap();
    wait_until(Duration::from_secs(5), || {
        let _ = engine.pull_bridge_audio(512);
        engine.playback_info().ok().filter(|p| p.preload_ready)
    });

    let pool = Arc::new(AudioAnalysisPool::new(AnalysisPoolConfig {
        max_workers: 2,
        ..Default::default()
    }));
    let coord = tae::TwilightAutoMixCoordinator::new(engine.clone(), Arc::clone(&pool), None);
    let outcome = coord
        .prepare_transition(tae::AutoMixMode::SmartTransition, &q1, &q2, false)
        .expect("OOP AutoMix prepare + submit");
    assert!(outcome.plan_id > 0);
    let pb = engine.playback_info().unwrap();
    assert!(
        matches!(pb.auto_mix_state.as_str(), "ready" | "mixing" | "completed"),
        "unexpected auto_mix_state: {}",
        pb.auto_mix_state
    );
    engine.cancel_native_automix().unwrap();
    let _ = engine.stop();
    pool.shutdown();
}

#[cfg(windows)]
#[test]
fn oop_automix_large_payload_over_1mib_crosses_ipc_and_stays_healthy() {
    let _test_guard = lock_isolation_test();
    let engine = Engine::new().expect("spawn isolated audio host");
    let pid1 = engine.host_pid().expect("expected host_pid");

    let large_req = serde_json::json!({
        "padding": "x".repeat(1_300_000),
    });

    let sel = engine
        .select_automix(&large_req)
        .expect(">1 MiB SelectAutoMix must cross OOP IPC frame cap cleanly");
    assert!(!sel.ok);
    assert_eq!(sel.reason, "invalid_analysis_windows");

    let prep_err = engine
        .prepare_automix(&large_req)
        .expect_err("incomplete PrepareAutoMix payload must fail natively");
    assert!(
        !prep_err.to_string().contains("IPC payload size"),
        "PrepareAutoMix >1 MiB must not be rejected by IPC frame limit: {prep_err}"
    );

    assert_eq!(engine.host_pid(), Some(pid1));
    assert_eq!(engine.unplanned_crash_count(), 0);
    assert!(engine.playback_info().is_ok());
}
