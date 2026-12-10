#![cfg(feature = "full")]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use twilight_core::{
    AppCore, AppCorePaths, PlaybackOrderMode, PlaybackResumeMode, PlaybackTransportState,
    playback::{AudioRecoveryKind as K, AudioRecoveryPhase as P, OutputChange},
    tae::{Engine, InputProvider, MemoryInputStream, OutputBackend, SeekableInputStream},
    twilight_db::queue::QueueInsertItem,
};
fn wav() -> Vec<u8> {
    let bytes = 48000u32 * 4 * 8;
    let mut v = b"RIFF".to_vec();
    v.extend((bytes + 36).to_le_bytes());
    v.extend(b"WAVEfmt ");
    v.extend(16u32.to_le_bytes());
    v.extend(1u16.to_le_bytes());
    v.extend(2u16.to_le_bytes());
    v.extend(48000u32.to_le_bytes());
    v.extend(192000u32.to_le_bytes());
    v.extend(4u16.to_le_bytes());
    v.extend(16u16.to_le_bytes());
    v.extend(b"data");
    v.extend(bytes.to_le_bytes());
    v.resize(bytes as usize + 44, 0);
    v
}
struct Input(Vec<u8>);
impl InputProvider for Input {
    fn open(&self, source: &str) -> Option<Box<dyn SeekableInputStream>> {
        source
            .starts_with("test-audio:")
            .then(|| Box::new(MemoryInputStream::new(self.0.clone())) as _)
    }
}
fn app(path: &std::path::Path) -> Arc<AppCore> {
    let app = AppCore::bootstrap(AppCorePaths::isolated(path), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.audio_output = OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
        s.playback_resume_mode = PlaybackResumeMode::TrackAndPosition;
    })
    .unwrap();
    app.attach_native_engine(Arc::new(Engine::new().unwrap()))
        .unwrap();
    app.playback()
        .edit_output_parameter(app.settings(), OutputChange::BufferFrames(0))
        .unwrap();
    app.playback()
        .native()
        .unwrap()
        .engine
        .set_input_provider(Some(Arc::new(Input(wav()))))
        .unwrap();
    let items = (0..3)
        .map(|_| QueueInsertItem {
            track_id: "duplicate".into(),
            snapshot_json: Some(
                serde_json::json!({"source":"test-audio:track.wav","duration":8}).to_string(),
            ),
        })
        .collect::<Vec<_>>();
    app.playback()
        .load_tracks(&items, 1, PlaybackOrderMode::ListLoop, "recovery", true)
        .unwrap();
    app.playback().seek(2.5).unwrap();
    app
}
#[test]
fn recovery_replaces_native_instance_preserves_occurrence_config_provider_and_manual_resume() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let p = app.playback();
    let n = p.native().unwrap();
    let clone = n.engine.clone();
    p.edit_output_parameter(app.settings(), OutputChange::BufferFrames(1024))
        .unwrap();
    p.set_volume(0.234).unwrap();
    p.pause().unwrap();
    let base = n.dsp.rack_state();
    let mut next = base.clone();
    next.processing.dsp_enabled = true;
    next.processing.direct_mode = false;
    next.graph.bypass_all = false;
    next.processing.crossfade_seconds = 3.25;
    app.save_dsp_rack(&base, next).unwrap();
    p.play().unwrap();
    let report_path =
        twilight_core::audio_diagnostics::export(&app, &dir.path().join("active.MD")).unwrap();
    let doc = std::fs::read_to_string(&report_path).unwrap();
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(report_path.with_extension("json")).unwrap())
            .unwrap();
    assert!(
        report["snapshot"]["diagnosis"]["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["code"] == "volume_not_unity")
    );
    assert!(doc.contains("volume_not_unity") && doc.contains("GPUI · Twilight Audio Engine"));
    assert!(!doc.contains("test-audio:track.wav"));
    let before = p.snapshot();
    let rack = n.dsp.rack_state();
    let generation = clone.generation();
    let lease = n.vis_tap.acquire().unwrap();
    let events = clone.subscribe_events();
    app.recover_audio(K::Engine, || Ok(())).unwrap();
    assert_eq!(clone.generation(), generation + 1);
    assert_eq!(p.audio_recovery_state().phase, P::Succeeded);
    let info = clone.playback_info().unwrap();
    assert_eq!(info.state, twilight_core::tae::PlaybackState::Stopped);
    assert!(info.source.is_empty());
    assert!((info.volume - 0.234).abs() < 1e-5);
    assert_eq!(n.dsp.confirmed_rack().unwrap().0, rack);
    assert_eq!(n.router.committed_config().preferred_buffer_size, 1024);
    assert_eq!(n.vis_tap.demand_count(), 1);
    let after = p.snapshot();
    assert_eq!(
        after.window.unwrap().current.unwrap().entry_id,
        before.window.unwrap().current.unwrap().entry_id
    );
    assert!((after.clock.position - 2.5).abs() < 0.05);
    assert_eq!(after.clock.state, PlaybackTransportState::Paused);
    p.tick(chrono::Utc::now().timestamp_millis()).unwrap();
    assert!((p.snapshot().clock.position - 2.5).abs() < 0.05);
    p.play().unwrap();
    assert_eq!(
        clone.playback_info().unwrap().source,
        "test-audio:track.wav"
    );
    assert!(clone.playback_info().unwrap().position >= 2.49);
    assert!(
        events
            .recv_timeout(std::time::Duration::from_secs(1))
            .is_ok()
    );
    drop(lease);
    assert_eq!(n.vis_tap.demand_count(), 0);
    p.stop().unwrap();
}
#[test]
fn failure_stays_stopped_retains_position_and_retry_rebuilds() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let p = app.playback();
    let engine = p.native().unwrap().engine.clone();
    let generation = engine.generation();
    assert!(
        app.recover_audio(K::WindowsServices, || Err(
            twilight_core::tae::TaeError::EngineOperation("injected maintenance failure".into())
        ))
        .is_err()
    );
    assert_eq!(engine.generation(), generation + 1);
    assert_eq!(p.audio_recovery_state().phase, P::Failed);
    assert!(p.play().is_err());
    assert_eq!(
        engine.playback_info().unwrap().state,
        twilight_core::tae::PlaybackState::Stopped
    );
    assert!((p.snapshot().clock.position - 2.5).abs() < 0.05);
    app.recover_audio(K::Engine, || Ok(())).unwrap();
    p.play().unwrap();
    assert!(engine.playback_info().unwrap().position >= 2.49);
    p.stop().unwrap();
}
#[test]
fn cancellation_has_no_effect_and_restart_excludes_inflight_readers() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let p = app.playback();
    let engine = p.native().unwrap().engine.clone();
    let generation = engine.generation();
    assert!(p.confirm_audio_recovery().unwrap());
    p.cancel_audio_recovery();
    assert_eq!(p.audio_recovery_state().phase, P::Cancelled);
    assert_eq!(engine.generation(), generation);
    let active = Arc::new(AtomicBool::new(true));
    let run = active.clone();
    let reader = engine.clone();
    let worker = std::thread::spawn(move || {
        while run.load(Ordering::Acquire) {
            reader.playback_info().unwrap();
            reader.dsp_graph_status().unwrap();
        }
    });
    app.recover_audio(K::Engine, || Ok(())).unwrap();
    active.store(false, Ordering::Release);
    worker.join().unwrap();
    assert_eq!(engine.generation(), generation + 1);
}

#[test]
fn denied_elevation_rebuilds_audio_but_allows_manual_resume() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path());
    let p = app.playback();
    let engine = &p.native().unwrap().engine;
    let generation = engine.generation();
    let error = app
        .recover_audio(K::WindowsServices, || {
            Err(twilight_core::tae::TaeError::Cancelled)
        })
        .unwrap_err();
    assert!(matches!(
        error,
        twilight_core::CoreError::Audio(twilight_core::tae::TaeError::Cancelled)
    ));
    assert_eq!(p.audio_recovery_state().phase, P::Cancelled);
    assert_eq!(engine.generation(), generation + 1);
    assert_eq!(
        engine.playback_info().unwrap().state,
        twilight_core::tae::PlaybackState::Stopped
    );
    p.play().unwrap();
    assert!(engine.playback_info().unwrap().position >= 2.49);
    p.stop().unwrap();
}

#[test]
fn unavailable_engine_never_starts_system_maintenance() {
    let dir = tempfile::tempdir().unwrap();
    let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    let p = app.playback();
    assert!(!p.confirm_audio_recovery().unwrap());
    assert!(
        app.recover_audio(K::WindowsServices, || panic!("unexpected maintenance"))
            .is_err()
    );
    assert_eq!(p.audio_recovery_state().phase, P::Idle);
}
