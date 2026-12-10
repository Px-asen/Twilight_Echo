use super::*;
use crate::settings::SettingsStore;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AudioRecoveryKind {
    Engine,
    WindowsServices,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AudioRecoveryPhase {
    #[default]
    Idle,
    Confirming,
    RestartingEngine,
    RestartingServices,
    Succeeded,
    Cancelled,
    Failed,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioRecoveryState {
    pub kind: Option<AudioRecoveryKind>,
    pub phase: AudioRecoveryPhase,
    pub engine_available: bool,
    pub windows_services_available: bool,
    pub error: Option<String>,
}
impl AudioRecoveryState {
    pub fn busy(&self) -> bool {
        matches!(
            self.phase,
            AudioRecoveryPhase::Confirming
                | AudioRecoveryPhase::RestartingEngine
                | AudioRecoveryPhase::RestartingServices
        )
    }
}
impl PlaybackCoordinator {
    pub(super) fn ensure_audio_recovered(&self) -> CoreResult<()> {
        let locale = self.resolved_locale();
        let s = self.audio_recovery_state();
        if s.busy() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "音频引擎正在恢复，请稍候",
                    "Audio engine is recovering; please wait",
                )
                .into(),
            ));
        }
        if s.phase == AudioRecoveryPhase::Failed {
            let _transport = self.transport_serial.lock();
            if matches!(
                self.clock.lock().snapshot().state,
                PlaybackTransportState::Playing | PlaybackTransportState::Loading
            ) {
                let now = now_epoch_ms();
                self.pause_listening_session(now);
                self.clock
                    .lock()
                    .set_transport(PlaybackTransportState::Paused, None, now);
            }
            return Err(CoreError::Conflict(s.error.clone().unwrap_or_else(|| {
                crate::i18n::pick(locale, "请先重试音频恢复", "Please retry audio recovery first")
                    .into()
            })));
        }
        Ok(())
    }
    pub fn audio_recovery_state(&self) -> AudioRecoveryState {
        let mut s = self.recovery.lock().clone();
        if let Some(n) = self.native.get() {
            s.engine_available = n.engine.can_restart_host();
            if !s.busy() {
                if let Some(reason) = n.engine.host_unavailable_reason() {
                    s.phase = AudioRecoveryPhase::Failed;
                    s.error = Some(reason);
                }
            }
        } else {
            s.engine_available = false;
        }
        s.windows_services_available = cfg!(windows);
        s
    }
    pub fn confirm_audio_recovery(&self) -> CoreResult<bool> {
        if !cfg!(windows) || !self.audio_recovery_state().engine_available {
            return Ok(false);
        }
        let mut s = self.recovery.lock();
        if s.busy() {
            return Ok(false);
        }
        *s = AudioRecoveryState {
            kind: Some(AudioRecoveryKind::WindowsServices),
            phase: AudioRecoveryPhase::Confirming,
            ..Default::default()
        };
        Ok(true)
    }
    pub fn cancel_audio_recovery(&self) {
        let mut s = self.recovery.lock();
        if s.phase == AudioRecoveryPhase::Confirming {
            s.phase = AudioRecoveryPhase::Cancelled;
        }
    }
    /// Queue occurrence and playhead remain logical state. Fresh native state stays empty/stopped
    /// until the explicit Play action reconstructs the prepared source window.
    pub fn recover_audio(
        &self,
        settings: &SettingsStore,
        kind: AudioRecoveryKind,
        maintenance: impl FnOnce() -> tae::TaeResult<()>,
    ) -> CoreResult<()> {
        let locale = settings.resolved_locale();
        let n = self
            .native
            .get()
            .filter(|stack| stack.engine.can_restart_host())
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "音频恢复需要独立音频引擎",
                        "Audio recovery requires a standalone audio engine",
                    )
                    .into(),
                )
            })?;
        if kind == AudioRecoveryKind::WindowsServices && !cfg!(windows) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "此操作需要 Windows 音频服务",
                    "This operation requires Windows audio services",
                )
                .into(),
            ));
        }
        {
            let mut s = self.recovery.lock();
            if s.busy()
                && !(s.phase == AudioRecoveryPhase::Confirming
                    && kind == AudioRecoveryKind::WindowsServices)
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "音频恢复正在进行",
                        "Audio recovery is already in progress",
                    )
                    .into(),
                ));
            }
            *s = AudioRecoveryState {
                kind: Some(kind),
                phase: AudioRecoveryPhase::RestartingEngine,
                ..Default::default()
            };
        }
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        let _ = self.poll_native(now_epoch_ms());
        let clock = self.clock.lock().snapshot().clone();
        let now = now_epoch_ms();
        let diagnostic_path = self
            .persistence
            .session_path
            .with_file_name("audio-recovery.jsonl");
        crate::audio_diagnostics::record_recovery(
            &diagnostic_path,
            "audio.recovery.before",
            serde_json::json!({
            "kind":kind,"playback":self.native().and_then(|n|n.engine.playback_info().ok()),"log":self.native().and_then(|n|n.engine.diagnostic_log(0,4000).ok())}),
        );
        self.pause_listening_session(now);
        *self.native_window.lock() = None;
        self.clock.lock().begin(
            PlaybackClockTransition {
                track_id: clock.track_id.clone(),
                position: clock.position,
                duration: Some(clock.duration),
                rate: Some(clock.rate),
                state: Some(if clock.track_id.is_empty() {
                    PlaybackTransportState::Idle
                } else {
                    PlaybackTransportState::Paused
                }),
            },
            now,
        );
        let result = (|| -> CoreResult<()> {
            let _ = n.engine.stop();
            self.flush_volume_preference(true)?;
            let saved = settings.snapshot();
            let desired = output_edit::native_config(&saved, None, None)?;
            let mut maintenance_result = Ok(());
            let maintenance = || {
                if kind == AudioRecoveryKind::WindowsServices {
                    self.recovery.lock().phase = AudioRecoveryPhase::RestartingServices;
                }
                maintenance_result = maintenance();
                self.recovery.lock().phase = AudioRecoveryPhase::RestartingEngine;
                Ok(())
            };
            self.automix.invalidate(Some(n), "service_changed");
            n.router.recover_engine(desired, &n.dsp, maintenance)?;
            self.last_engine_generation
                .store(n.engine.generation(), std::sync::atomic::Ordering::Release);
            self.engine_events.lock().clear();
            self.automix.bind_stack(n, &saved);
            n.dsp.request_playback_rate(clock.rate)?;
            n.router.set_desired_volume(
                self.song_gain(*self.volume.read(), *self.sleep_fade_gain.read()),
            )?;
            let info = n.engine.playback_info()?;
            if !info.source.is_empty() || info.state != tae::PlaybackState::Stopped {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "重建后的音频引擎没有确认停止状态",
                        "Rebuilt audio engine did not confirm stopped state",
                    )
                    .into(),
                ));
            }
            self.save_playback_session(saved.playback_resume_mode)?;
            maintenance_result?;
            Ok(())
        })();
        let mut s = self.recovery.lock();
        match &result {
            Ok(()) => {
                s.phase = AudioRecoveryPhase::Succeeded;
                s.error = None;
                *self.route_warning.lock() = None;
            }
            Err(CoreError::Audio(tae::TaeError::Cancelled)) => {
                s.phase = AudioRecoveryPhase::Cancelled;
                s.error = None;
                *self.route_warning.lock() = None;
            }
            Err(e) => {
                if let Some(n) = self.native.get() {
                    let _ = n.engine.stop();
                }
                s.phase = AudioRecoveryPhase::Failed;
                s.error = Some(match e {
                    CoreError::Audio(tae::TaeError::EngineOperation(reason)) => reason.clone(),
                    _ => e.to_string(),
                });
                *self.route_warning.lock() = Some(e.to_string());
            }
        }
        drop(s);
        crate::audio_diagnostics::record_recovery(
            &diagnostic_path,
            "audio.recovery.finished",
            serde_json::to_value(self.audio_recovery_state()).unwrap_or_default(),
        );
        result
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::{AppCore, AppCorePaths};
    use std::time::{Duration, Instant};

    fn terminate_pid(pid: u32) {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn OpenProcess(
                dw_desired_access: u32,
                b_inherit_handle: i32,
                dw_process_id: u32,
            ) -> *mut c_void;
            fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;
            fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
            fn CloseHandle(h_object: *mut c_void) -> i32;
        }
        unsafe {
            let h = OpenProcess(0x0001 | 0x0010_0000, 0, pid);
            assert!(!h.is_null(), "OpenProcess failed for pid {pid}");
            assert_ne!(TerminateProcess(h, 0xC000_0005), 0);
            let _ = WaitForSingleObject(h, 0xFFFF_FFFF);
            CloseHandle(h);
        }
    }

    fn wait_pid_change(engine: &Engine, prev: u32) -> u32 {
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            if let Some(pid) = engine.host_pid()
                && pid != prev
            {
                return pid;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for host respawn"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[test]
    fn audio_recovery_state_tracks_native_presence_and_fatal_host_latch() {
        let dir = tempfile::tempdir().unwrap();
        let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
        app.update_settings(|s| {
            s.watch_library = false;
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
        })
        .unwrap();

        // Without native engine attached, engine_available must be false.
        let unattached = app.playback().audio_recovery_state();
        assert!(!unattached.engine_available);
        assert_eq!(unattached.phase, AudioRecoveryPhase::Idle);

        let engine = Arc::new(Engine::new().unwrap());
        app.attach_native_engine(engine.clone()).unwrap();
        let healthy = app.playback().audio_recovery_state();
        assert!(healthy.engine_available);
        assert_eq!(healthy.phase, AudioRecoveryPhase::Idle);

        // Trip the 3-crash fatal latch on the isolated host.
        let pid1 = engine.host_pid().unwrap();
        terminate_pid(pid1);
        let pid2 = wait_pid_change(&engine, pid1);
        terminate_pid(pid2);
        let pid3 = wait_pid_change(&engine, pid2);
        terminate_pid(pid3);

        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            let st = app.playback().audio_recovery_state();
            if st.phase == AudioRecoveryPhase::Failed {
                assert!(st.engine_available);
                assert!(st.error.is_some());
                break;
            }
            assert!(
                Instant::now() < deadline,
                "fatal latch did not surface in audio_recovery_state"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(app.playback().ensure_audio_recovered().is_err());

        // Manual recovery clears the fatal latch and restores healthy state.
        app.recover_audio(AudioRecoveryKind::Engine, || Ok(()))
            .unwrap();
        let recovered = app.playback().audio_recovery_state();
        assert!(recovered.engine_available);
        assert_eq!(recovered.phase, AudioRecoveryPhase::Succeeded);
        assert!(recovered.error.is_none());
        assert!(engine.host_pid().is_some());
        app.prepare_shutdown().unwrap();
    }
}
