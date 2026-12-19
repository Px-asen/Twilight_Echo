use super::*;

/// Sleep timer trigger mode (`minutes | trackEnd | queueEnd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SleepTimerMode {
    /// Countdown timer / wall-clock deadline (`ends_at_ms`).
    Minutes,
    /// Stop/pause when the active track finishes.
    TrackEnd,
    /// Stop/pause when the active queue reaches its end.
    QueueEnd,
}

/// Schedule clock domain for host-bound countdowns (`elapsed | local`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SleepTimerClockKind {
    /// Monotonic uptime milliseconds.
    Elapsed,
    /// Local wall-clock epoch milliseconds.
    Local,
}

/// Portable OS-aware schedule metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepTimerSchedule {
    /// Schedule identifier.
    pub id: String,
    /// Clock basis.
    pub clock: SleepTimerClockKind,
    /// Target deadline in clock units (ms).
    pub deadline_ms: i64,
    /// OS boot session identifier guarding stale restores across reboots.
    pub boot_id: String,
    /// Optional local YYYY-MM-DD guard.
    pub local_date: Option<String>,
    /// Optional local hour (`0..=23`).
    pub hour: Option<u8>,
    /// Optional local minute (`0..=59`).
    pub minute: Option<u8>,
}

/// Active/fired sleep timer state (`src/shared/sleepTimer.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepTimerState {
    /// Desktop Tools stops transport; portable callers keep their existing pause behavior.
    #[serde(default)]
    pub desktop_stop: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    /// Trigger mode.
    pub mode: SleepTimerMode,
    /// Deadline epoch ms when `mode == Minutes`.
    pub ends_at_ms: Option<i64>,
    /// Linear fade duration (`0..=120` seconds).
    pub fade_seconds: u32,
    /// Currently armed.
    pub active: bool,
    /// Already triggered (begun fade/waiting for track end).
    pub triggered: bool,
    /// Trigger revision monotonically assigned when firing.
    pub trigger_revision: Option<u64>,
    /// Whether countdown continues until current track finishes.
    pub finish_current_track: bool,
    /// Waiting for natural track boundary after deadline elapsed.
    pub waiting_for_track_end: bool,
    /// Optional clock schedule metadata.
    pub schedule: Option<SleepTimerSchedule>,
}

/// Event emitted when sleep timer ticks or triggers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SleepTimerAction {
    /// Timer still active or idle.
    None,
    /// Wait for current track boundary before pausing.
    ArmWaitTrackEnd,
    /// Apply temporary linear gain attenuation `[0.0, 1.0]` without altering user `software_volume`.
    FadeGain(f64),
    /// Fade complete or zero-fade trigger -> pause/stop playback now.
    PauseNow,
    /// Stop the desktop transport before restoring temporary gain.
    StopNow,
}

/// Manages armed sleep timer state, track/queue boundary triggers, and linear fade calculation.
#[derive(Debug, Default, Clone)]
pub struct SleepTimerController {
    state: Option<SleepTimerState>,
    trigger_revision: u64,
    armed_at_ms: i64,
    fade_deadline_ms: Option<i64>,
    stop_acknowledged: bool,
    flush_fired_timer: bool,
}

impl SleepTimerController {
    /// Creates an inactive sleep timer controller.
    pub fn new() -> Self {
        Self::default()
    }

    /// Configures a countdown (`minutes` clamped `1..=720`, `fade_seconds` clamped `0..=120`),
    /// track-end, or queue-end sleep timer.
    pub fn configure(
        &mut self,
        mode: SleepTimerMode,
        minutes: u32,
        settings: SleepTimerSettings,
        finish_current_track: bool,
        now_ms: i64,
    ) -> SleepTimerState {
        let clamped_min = minutes.clamp(1, 720) as i64;
        let fade_sec = settings.fade_seconds.min(120);
        let ends_at = (mode == SleepTimerMode::Minutes).then_some(now_ms + clamped_min * 60_000);
        self.armed_at_ms = now_ms;
        self.fade_deadline_ms = None;
        self.stop_acknowledged = false;
        self.flush_fired_timer = false;
        let next = SleepTimerState {
            desktop_stop: false,
            minutes: (mode == SleepTimerMode::Minutes).then_some(clamped_min as u32),
            mode,
            ends_at_ms: ends_at,
            fade_seconds: fade_sec,
            active: true,
            triggered: false,
            trigger_revision: None,
            finish_current_track,
            waiting_for_track_end: false,
            schedule: None,
        };
        self.state = Some(next.clone());
        next
    }

    /// Cancels any active or fading sleep timer and restores full gain (`1.0`).
    pub fn cancel(&mut self) {
        self.state = None;
        self.fade_deadline_ms = None;
    }

    /// Current sleep timer state snapshot.
    pub fn state(&self) -> Option<&SleepTimerState> {
        self.state.as_ref()
    }

    fn finish(&mut self) -> SleepTimerAction {
        self.fade_deadline_ms = None;
        if self.state.as_ref().is_some_and(|s| s.desktop_stop) {
            SleepTimerAction::StopNow
        } else {
            self.state = None;
            SleepTimerAction::PauseNow
        }
    }

    fn fire(&mut self, now: i64, audible: bool) -> SleepTimerAction {
        let st = self.state.as_mut().unwrap();
        st.active = false;
        st.triggered = true;
        self.flush_fired_timer = st.desktop_stop;
        self.trigger_revision += 1;
        st.trigger_revision = Some(self.trigger_revision);
        if st.finish_current_track && st.mode == SleepTimerMode::Minutes && audible {
            st.waiting_for_track_end = true;
            return SleepTimerAction::ArmWaitTrackEnd;
        }
        if st.fade_seconds > 0 && (!st.desktop_stop || audible) {
            self.fade_deadline_ms = Some(now + i64::from(st.fade_seconds) * 1_000);
            SleepTimerAction::FadeGain(1.)
        } else {
            self.finish()
        }
    }

    /// Advance the countdown or the temporary fade; a completed desktop stop remains visible.
    pub fn tick(&mut self, now_ms: i64, is_playing: bool) -> SleepTimerAction {
        let Some(st) = self.state.as_ref() else {
            return SleepTimerAction::None;
        };
        if self.stop_acknowledged || st.waiting_for_track_end {
            return SleepTimerAction::None;
        }
        if st.triggered {
            if let Some(end) = self.fade_deadline_ms
                && end > now_ms
                && (!st.desktop_stop || is_playing)
            {
                return SleepTimerAction::FadeGain(
                    ((end - now_ms) as f64 / (f64::from(st.fade_seconds) * 1000.)).clamp(0., 1.),
                );
            }
            return self.finish();
        }
        if st.active
            && st.mode == SleepTimerMode::Minutes
            && st.ends_at_ms.is_some_and(|e| now_ms >= e)
        {
            return self.fire(now_ms, is_playing);
        }
        SleepTimerAction::None
    }

    /// A boundary predating configuration, or a manual skip, cannot trigger this timer.
    pub fn on_boundary(&mut self, is_queue_end: bool, occurred_at_ms: i64) -> SleepTimerAction {
        let Some(st) = self.state.as_mut() else {
            return SleepTimerAction::None;
        };
        if occurred_at_ms < self.armed_at_ms {
            return SleepTimerAction::None;
        }
        if st.waiting_for_track_end {
            st.waiting_for_track_end = false;
            if st.fade_seconds > 0 {
                self.fade_deadline_ms = Some(occurred_at_ms + i64::from(st.fade_seconds) * 1000);
                return SleepTimerAction::FadeGain(1.);
            }
            return self.finish();
        }
        if st.active
            && (st.mode == SleepTimerMode::TrackEnd
                || (st.mode == SleepTimerMode::QueueEnd && is_queue_end))
        {
            return self.fire(occurred_at_ms, true);
        }
        SleepTimerAction::None
    }
}

impl PlaybackCoordinator {
    pub(super) fn restore_desktop_timer(&self, saved: Option<SleepTimerState>, now: i64) {
        if let Some(state) = saved.filter(|s| {
            s.desktop_stop
                && s.active
                && !s.triggered
                && s.fade_seconds <= 120
                && (s.mode != SleepTimerMode::Minutes || s.ends_at_ms.is_some_and(|at| at > now))
        }) {
            let mut timer = self.sleep_timer.lock();
            timer.armed_at_ms = now;
            timer.state = Some(state);
            timer.fade_deadline_ms = None;
            timer.stop_acknowledged = false;
        }
    }

    /// Configures sleep timer countdown/boundary.
    pub fn configure_sleep_timer(
        &self,
        mode: SleepTimerMode,
        minutes: u32,
        settings: SleepTimerSettings,
        finish_current_track: bool,
    ) -> SleepTimerState {
        let _transport = self.transport_serial.lock();
        self.sleep_timer.lock().configure(
            mode,
            minutes,
            settings,
            finish_current_track,
            now_epoch_ms(),
        )
    }

    /// Commit against the observed timer, not a newer deadline or a timer that has just fired.
    pub fn edit_desktop_sleep_timer(
        &self,
        expected: Option<&SleepTimerState>,
        selection: Option<(SleepTimerMode, u32)>,
        settings: &AppSettings,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
        if self.sleep_timer.lock().state() != expected {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "睡眠定时器已变化，请重新选择",
                    "Sleep timer changed; please select again",
                )
                .into(),
            ));
        }
        let previous_gain = self.gain.lock().fade;
        self.apply_sleep_fade_gain(1.)?;
        let mut timer = self.sleep_timer.lock();
        let previous = timer.clone();
        if let Some((mode, minutes)) = selection {
            timer.configure(mode, minutes, settings.sleep_timer, false, now_epoch_ms());
            timer.state.as_mut().unwrap().desktop_stop = true;
        } else {
            timer.cancel();
        }
        drop(timer);
        if let Err(e) = self.save_playback_session(settings.playback_resume_mode) {
            *self.sleep_timer.lock() = previous;
            self.apply_sleep_fade_gain(previous_gain)?;
            return Err(e);
        }
        Ok(self.snapshot())
    }

    pub(super) fn persist_fired_timer(&self) -> CoreResult<()> {
        if self.sleep_timer.lock().flush_fired_timer {
            self.save_playback_session(*self.resume_mode.read())?;
            self.sleep_timer.lock().flush_fired_timer = false;
        }
        Ok(())
    }

    pub(super) fn finish_desktop_stop(&self, now: i64) -> CoreResult<()> {
        self.finish_listening_session(now, false);
        self.reset_ab_loop_for_entry(None, None);
        self.automix.invalidate(self.native.get(), "stopped");
        if let Some(stack) = self.native.get() {
            stack.engine.stop()?;
        }
        if let Some(cursor) = self.native_window.lock().as_mut() {
            cursor.terminal_boundary = false;
        }
        self.clock.lock().reset(now);
        *self.last_played_entry.lock() = None;
        *self.stream_title.lock() = None;
        self.apply_sleep_fade_gain(1.)?;
        self.sleep_timer.lock().stop_acknowledged = true;
        self.persist_fired_timer()
    }

    pub(super) fn interrupt_desktop_stop(&self) -> CoreResult<()> {
        if self
            .sleep_timer
            .lock()
            .state()
            .is_some_and(|s| s.desktop_stop && s.triggered)
        {
            self.apply_sleep_fade_gain(1.)?;
            self.sleep_timer.lock().cancel();
        }
        Ok(())
    }

    /// Cancels sleep timer and restores full volume gain.
    pub fn cancel_sleep_timer(&self) {
        let _transport = self.transport_serial.lock();
        self.sleep_timer.lock().cancel();
        let _ = self.apply_sleep_fade_gain(1.0);
    }
}
