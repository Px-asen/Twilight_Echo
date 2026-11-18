//! Core playback coordinator: monotonic [`PlaybackSessionClock`], [`SleepTimerController`]
//! (scheduled pause, track-end, linear fade shutdown), `LibraryNativeQueueMaintainer` 2-slot
//! native queue feeder, full `tae` DSP/router/audition/analysis/visualization/AutoMix wiring,
//! and atomic `playback-session.json` & `queue-workspace.json` stores.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, RwLock};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tae::analysis::{AnalysisPoolConfig, AudioAnalysisPool, VisualizationLease, VisualizationTap};
use tae::automix::{AutoMixPipelineOutcome, TwilightAutoMixCoordinator};
use tae::dsp::{AuditionBranch, AuditionStatus, DspAuditionManager, DspOrchestrator};
use tae::router::{OutputRouteOutcome, OutputRouter};
use tae::types::{
    AudioProcessingSettings, AutoMixMode, DspGraphConfig, DspGraphStatus, OutputConfig,
    PlaybackInfo, QueueItem as TaeQueueItem, ReplayGainTags as TaeReplayGainTags,
    VisualizationData, VisualizationOptions,
};
use tae::vst3::Vst3CatalogService;
use tae::{Engine, InputProvider};
use twilight_db::TwilightDb;
use twilight_db::queue::{
    LibraryNativeQueueMaintainer, LibraryQueueEdit, QueueEntryView, QueueInsertItem, QueueOrder,
    QueuePlayMode, QueuePlaybackWindow, clone_library_queue, create_library_queue,
    edit_library_queue, read_queue_page,
};
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};
use uuid::Uuid;

use crate::error::{CoreError, CoreResult};
use crate::settings::{
    AppSettings, PlaybackOrderMode, PlaybackResumeMode, PreviousButtonAction, SleepTimerSettings,
};

/// Maximum named queue workspace sessions retained in `queue-workspace.json`.
pub const MAX_QUEUE_SESSIONS: usize = 20;
/// Maximum playback order history entries retained in `queue-workspace.json`.
pub const MAX_PLAYBACK_ORDER_ENTRIES: usize = 200;
/// Maximum JSON file size for playback session and workspace documents (`8 MiB`).
pub const MAX_PLAYBACK_JSON_BYTES: usize = 8 * 1024 * 1024;
/// Threshold (seconds) after which Previous Track restarts the current track when
/// `PreviousButtonAction::Restart` is selected.
pub const PREVIOUS_RESTART_THRESHOLD_SECONDS: f64 = 3.0;

// =========================================================================
// 1. PlaybackSessionClock
// =========================================================================

/// Normalized transport state mirrored by [`PlaybackSessionClock`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackTransportState {
    /// No active media loaded.
    #[default]
    Idle,
    /// Preparing decoder / buffering start.
    Loading,
    /// Actively advancing audio output.
    Playing,
    /// Paused with playhead preserved.
    Paused,
    /// Native heartbeat missed prediction gap (`needs_resync = true`).
    Stalled,
    /// Reached natural end of track.
    Ended,
}

/// Origin of a clock snapshot or sample update.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlaybackSampleSource {
    /// Direct position event from native audio engine.
    NativeTimePos,
    /// Coarse `PlaybackInfo` poll snapshot.
    NativeInfo,
    /// Explicit local user/core transport command (`play`, `seek`, `pause`).
    #[default]
    Intent,
}

/// Reason why a clock sample was rejected by [`PlaybackSessionClock::ingest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlaybackClockRejectReason {
    /// Sample carries an outdated transition epoch.
    StaleEpoch,
    /// Sample timestamp predates `last_progress_at`.
    StaleSample,
    /// Sample refers to a different `track_id`.
    WrongTrack,
    /// Position jumped backward without an expected seek/rewind transition.
    UnexpectedRewind,
    /// Position fell outside the confirmation tolerance window during a transition guard.
    TransitionMismatch,
    /// Repeated identical timestamp & position sample.
    DuplicateSample,
}

/// Snapshot emitted by [`PlaybackSessionClock`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackClockSnapshot {
    /// Current track identifier.
    pub track_id: String,
    /// Monotonic transition/seek epoch preventing stale event leakage.
    pub epoch: u64,
    /// Current playback position (seconds).
    pub position: f64,
    /// Known track duration (seconds).
    pub duration: f64,
    /// Playback speed multiplier (clamped `>= 0.01`).
    pub rate: f64,
    /// Transport state.
    pub state: PlaybackTransportState,
    /// Monotonic publication revision counter.
    pub revision: u64,
    /// Timestamp (ms) at which this snapshot was anchored/sampled.
    pub sampled_at_ms: i64,
    /// Origin of this snapshot.
    pub source: PlaybackSampleSource,
    /// `true` when engine missed `max_prediction_gap_ms` while `Playing`/`Loading`.
    pub needs_resync: bool,
}

/// Incoming clock transition command (track start / seek).
#[derive(Debug, Clone)]
pub struct PlaybackClockTransition {
    /// Target track ID.
    pub track_id: String,
    /// Starting position in seconds.
    pub position: f64,
    /// Optional known duration in seconds.
    pub duration: Option<f64>,
    /// Optional playback rate.
    pub rate: Option<f64>,
    /// Initial transport state (defaults to `Loading`).
    pub state: Option<PlaybackTransportState>,
}

/// Incoming native engine position/state sample.
#[derive(Debug, Clone)]
pub struct PlaybackClockSample {
    /// Track identifier reported by the engine.
    pub track_id: String,
    /// Transition epoch associated with the sample.
    pub epoch: u64,
    /// Engine playhead position (seconds).
    pub position: f64,
    /// Optional updated duration (seconds).
    pub duration: Option<f64>,
    /// Optional updated rate.
    pub rate: Option<f64>,
    /// Optional updated transport state.
    pub state: Option<PlaybackTransportState>,
    /// Sample timestamp in epoch/monotonic ms.
    pub sampled_at_ms: i64,
    /// Sample source classification.
    pub source: PlaybackSampleSource,
    /// Explicitly permits backward position jumps (e.g. A-B loop rewind).
    pub expected_rewind: bool,
}

/// Outcome returned by [`PlaybackSessionClock::ingest`].
#[derive(Debug, Clone)]
pub struct PlaybackClockIngestResult {
    /// Whether the sample was accepted as valid for the current epoch.
    pub accepted: bool,
    /// Diagnostic rejection cause when `accepted == false`.
    pub reason: Option<PlaybackClockRejectReason>,
    /// Resulting clock snapshot.
    pub snapshot: PlaybackClockSnapshot,
    /// `true` when observed engine position strictly advanced beyond tolerance.
    pub advanced: bool,
}

/// Monotonic presentation playhead clock matching `src/renderer/src/utils/playbackSessionClock.ts`.
#[derive(Debug, Clone)]
pub struct PlaybackSessionClock {
    max_prediction_gap_ms: i64,
    confirmation_tolerance_seconds: f64,
    transition_guard_ms: i64,
    rewind_tolerance_seconds: f64,
    current: PlaybackClockSnapshot,
    anchor_position: f64,
    anchor_at_ms: i64,
    last_progress_at_ms: i64,
    last_observed_position: f64,
    transition_at_ms: Option<i64>,
    transition_guard_until_ms: i64,
    transition_position: f64,
}

impl PlaybackSessionClock {
    /// Creates a new idle clock initialized at `now_ms`.
    pub fn new(now_ms: i64) -> Self {
        Self {
            max_prediction_gap_ms: 1_500,
            confirmation_tolerance_seconds: 1.5,
            transition_guard_ms: 3_000,
            rewind_tolerance_seconds: 0.05,
            current: PlaybackClockSnapshot {
                track_id: String::new(),
                epoch: 0,
                position: 0.0,
                duration: 0.0,
                rate: 1.0,
                state: PlaybackTransportState::Idle,
                revision: 0,
                sampled_at_ms: now_ms,
                source: PlaybackSampleSource::Intent,
                needs_resync: false,
            },
            anchor_position: 0.0,
            anchor_at_ms: now_ms,
            last_progress_at_ms: now_ms,
            last_observed_position: 0.0,
            transition_at_ms: None,
            transition_guard_until_ms: 0,
            transition_position: 0.0,
        }
    }

    /// Returns the active snapshot.
    pub fn snapshot(&self) -> &PlaybackClockSnapshot {
        &self.current
    }

    /// Current monotonic epoch.
    pub fn epoch(&self) -> u64 {
        self.current.epoch
    }

    /// Starts a new track/transition epoch (`epoch += 1`) with transition guard active.
    pub fn begin(
        &mut self,
        transition: PlaybackClockTransition,
        now_ms: i64,
    ) -> &PlaybackClockSnapshot {
        let pos = sanitize_pos(transition.position);
        let dur = sanitize_dur(transition.duration.unwrap_or(self.current.duration));
        let clamped_pos = if dur > 0.0 { pos.min(dur) } else { pos };
        self.current = PlaybackClockSnapshot {
            track_id: transition.track_id,
            epoch: self.current.epoch + 1,
            position: clamped_pos,
            duration: dur,
            rate: sanitize_rate(transition.rate.unwrap_or(self.current.rate)),
            state: transition.state.unwrap_or(PlaybackTransportState::Loading),
            revision: self.current.revision + 1,
            sampled_at_ms: now_ms,
            source: PlaybackSampleSource::Intent,
            needs_resync: false,
        };
        self.anchor_position = self.current.position;
        self.anchor_at_ms = now_ms;
        self.last_progress_at_ms = now_ms;
        self.last_observed_position = self.current.position;
        self.transition_at_ms = Some(now_ms);
        self.transition_guard_until_ms = now_ms + self.transition_guard_ms;
        self.transition_position = self.current.position;
        &self.current
    }

    /// Initiates a seek within the active track by bumping the epoch.
    pub fn seek(
        &mut self,
        position: f64,
        state: Option<PlaybackTransportState>,
        now_ms: i64,
    ) -> &PlaybackClockSnapshot {
        let tid = self.current.track_id.clone();
        let dur = self.current.duration;
        let rate = self.current.rate;
        let next_state = state.unwrap_or(self.current.state);
        self.begin(
            PlaybackClockTransition {
                track_id: tid,
                position,
                duration: Some(dur),
                rate: Some(rate),
                state: Some(next_state),
            },
            now_ms,
        )
    }

    /// Updates transport state (`Playing`, `Paused`, etc.) and optional playback rate.
    pub fn set_transport(
        &mut self,
        state: PlaybackTransportState,
        rate: Option<f64>,
        now_ms: i64,
    ) -> &PlaybackClockSnapshot {
        if matches!(
            state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        ) && !matches!(
            self.current.state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        ) {
            self.anchor_position = self.current.position;
            self.anchor_at_ms = now_ms;
            self.last_progress_at_ms = now_ms;
        } else if !matches!(
            state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        ) {
            self.current.position = self.position_at(now_ms);
            self.anchor_position = self.current.position;
            self.anchor_at_ms = now_ms;
        }
        self.current.state = state;
        if let Some(r) = rate {
            self.current.rate = sanitize_rate(r);
        }
        if state != PlaybackTransportState::Stalled {
            self.current.needs_resync = false;
        }
        self.current.sampled_at_ms = now_ms;
        self.current.revision += 1;
        &self.current
    }

    /// Updates known track duration and clamps current position.
    pub fn set_duration(&mut self, duration: f64, now_ms: i64) -> &PlaybackClockSnapshot {
        self.current.duration = sanitize_dur(duration);
        if self.current.duration > 0.0 {
            self.current.position = self.current.position.min(self.current.duration);
        }
        self.current.sampled_at_ms = now_ms;
        self.current.revision += 1;
        &self.current
    }

    /// Ingests an authoritative sample from the native engine with epoch/rewind/transition guards.
    pub fn ingest(&mut self, sample: PlaybackClockSample) -> PlaybackClockIngestResult {
        if sample.track_id != self.current.track_id {
            return PlaybackClockIngestResult {
                accepted: false,
                reason: Some(PlaybackClockRejectReason::WrongTrack),
                snapshot: self.current.clone(),
                advanced: false,
            };
        }
        if sample.epoch != self.current.epoch {
            return PlaybackClockIngestResult {
                accepted: false,
                reason: Some(PlaybackClockRejectReason::StaleEpoch),
                snapshot: self.current.clone(),
                advanced: false,
            };
        }
        if sample.sampled_at_ms < self.last_progress_at_ms {
            return PlaybackClockIngestResult {
                accepted: false,
                reason: Some(PlaybackClockRejectReason::StaleSample),
                snapshot: self.current.clone(),
                advanced: false,
            };
        }

        let pos = sanitize_pos(sample.position);
        let at = sample.sampled_at_ms;
        if let Some(t_at) = self.transition_at_ms {
            if at > self.transition_guard_until_ms {
                self.transition_at_ms = None;
            } else if !sample.expected_rewind {
                let st = sample.state.unwrap_or(self.current.state);
                let elapsed = matches!(
                    st,
                    PlaybackTransportState::Playing | PlaybackTransportState::Loading
                )
                .then(|| ((at - t_at).max(0) as f64 / 1_000.0) * self.current.rate)
                .unwrap_or(0.0);
                if (pos - (self.transition_position + elapsed)).abs()
                    > self.confirmation_tolerance_seconds
                {
                    return PlaybackClockIngestResult {
                        accepted: false,
                        reason: Some(PlaybackClockRejectReason::TransitionMismatch),
                        snapshot: self.current.clone(),
                        advanced: false,
                    };
                }
            }
        }

        let rewind = pos + self.rewind_tolerance_seconds < self.last_observed_position;
        if rewind && !sample.expected_rewind {
            return PlaybackClockIngestResult {
                accepted: false,
                reason: Some(PlaybackClockRejectReason::UnexpectedRewind),
                snapshot: self.current.clone(),
                advanced: false,
            };
        }

        let advanced = pos > self.last_observed_position + self.rewind_tolerance_seconds;
        if !advanced && !rewind && at == self.last_progress_at_ms {
            return PlaybackClockIngestResult {
                accepted: false,
                reason: Some(PlaybackClockRejectReason::DuplicateSample),
                snapshot: self.current.clone(),
                advanced: false,
            };
        }

        self.last_observed_position = pos;
        let next_state = sample.state.unwrap_or(self.current.state);
        let interpolating = matches!(
            next_state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        );
        if interpolating && !sample.expected_rewind && !rewind {
            let behind = self.position_at(at) - pos;
            if behind > 0.0 && advanced {
                // Keep presentation anchor moving smoothly forward without walking backward.
                self.last_progress_at_ms = at;
                return PlaybackClockIngestResult {
                    accepted: true,
                    reason: None,
                    snapshot: self.current.clone(),
                    advanced: false,
                };
            }
        }
        if !advanced && !rewind && interpolating {
            return PlaybackClockIngestResult {
                accepted: true,
                reason: None,
                snapshot: self.current.clone(),
                advanced: false,
            };
        }

        let dur = sanitize_dur(sample.duration.unwrap_or(self.current.duration));
        self.current.duration = dur;
        self.current.position = if dur > 0.0 { pos.min(dur) } else { pos };
        if let Some(r) = sample.rate {
            self.current.rate = sanitize_rate(r);
        }
        self.current.state = next_state;
        self.current.source = sample.source;
        self.current.needs_resync = false;
        self.current.sampled_at_ms = at;
        self.current.revision += 1;

        self.anchor_position = self.current.position;
        self.anchor_at_ms = at;
        self.last_progress_at_ms = at;

        PlaybackClockIngestResult {
            accepted: true,
            reason: None,
            snapshot: self.current.clone(),
            advanced,
        }
    }

    /// Interpolates current playhead position at `at_ms`.
    pub fn position_at(&self, at_ms: i64) -> f64 {
        if !matches!(
            self.current.state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        ) {
            return self.current.position;
        }
        let gap = (at_ms - self.last_progress_at_ms).max(0);
        if gap > self.max_prediction_gap_ms {
            return self.current.position;
        }
        let est = sanitize_pos(
            self.anchor_position
                + ((at_ms - self.anchor_at_ms).max(0) as f64 / 1_000.0) * self.current.rate,
        );
        if self.current.duration > 0.0 {
            est.min(self.current.duration)
        } else {
            est
        }
    }

    /// Evaluates presentation state at `at_ms`, flagging `Stalled` (`needs_resync = true`) if
    /// no heartbeat arrived within `max_prediction_gap_ms`.
    pub fn estimate(&mut self, at_ms: i64) -> Option<PlaybackClockSnapshot> {
        if !matches!(
            self.current.state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        ) {
            return None;
        }
        let elapsed = (at_ms - self.last_progress_at_ms).max(0);
        if elapsed > self.max_prediction_gap_ms {
            if !self.current.needs_resync {
                self.current.state = PlaybackTransportState::Stalled;
                self.current.needs_resync = true;
                self.current.revision += 1;
                self.current.sampled_at_ms = at_ms;
            }
            return Some(self.current.clone());
        }

        let pos = self.position_at(at_ms);
        self.current.position = pos;
        self.current.source = PlaybackSampleSource::Intent;
        self.current.needs_resync = false;
        self.current.sampled_at_ms = at_ms;
        self.current.revision += 1;
        self.anchor_position = pos;
        self.anchor_at_ms = at_ms;
        Some(self.current.clone())
    }

    /// Clears `needs_resync` flag after manual recovery.
    pub fn clear_resync(&mut self) {
        if self.current.needs_resync {
            self.current.needs_resync = false;
            self.current.revision += 1;
        }
    }

    /// Resets clock to idle (`epoch += 1`).
    pub fn reset(&mut self, now_ms: i64) -> &PlaybackClockSnapshot {
        self.current = PlaybackClockSnapshot {
            track_id: String::new(),
            epoch: self.current.epoch + 1,
            position: 0.0,
            duration: 0.0,
            rate: 1.0,
            state: PlaybackTransportState::Idle,
            revision: self.current.revision + 1,
            sampled_at_ms: now_ms,
            source: PlaybackSampleSource::Intent,
            needs_resync: false,
        };
        self.anchor_position = 0.0;
        self.anchor_at_ms = now_ms;
        self.last_progress_at_ms = now_ms;
        self.last_observed_position = 0.0;
        self.transition_at_ms = None;
        self.transition_guard_until_ms = 0;
        self.transition_position = 0.0;
        &self.current
    }
}

#[inline]
fn sanitize_pos(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

#[inline]
fn sanitize_dur(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

#[inline]
fn sanitize_rate(v: f64) -> f64 {
    if v.is_finite() { v.max(0.01) } else { 1.0 }
}

// =========================================================================
// 2. SleepTimerController & Linear Fade Shutdown
// =========================================================================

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
}

/// Manages armed sleep timer state, track/queue boundary triggers, and linear fade calculation.
#[derive(Debug, Default)]
pub struct SleepTimerController {
    state: Option<SleepTimerState>,
    trigger_revision: u64,
    armed_at_ms: i64,
    fade_deadline_ms: Option<i64>,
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
        let next = SleepTimerState {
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

    /// Advances timer/fade at `now_ms`, returning the transport action & fade gain.
    pub fn tick(&mut self, now_ms: i64, is_playing: bool) -> SleepTimerAction {
        let Some(ref mut st) = self.state else {
            return SleepTimerAction::None;
        };

        if st.triggered {
            if st.waiting_for_track_end {
                return SleepTimerAction::None;
            }
            if let Some(deadline) = self.fade_deadline_ms {
                let remaining_ms = deadline - now_ms;
                if remaining_ms <= 0 || st.fade_seconds == 0 {
                    self.state = None;
                    self.fade_deadline_ms = None;
                    return SleepTimerAction::PauseNow;
                }
                let ratio =
                    (remaining_ms as f64 / (f64::from(st.fade_seconds) * 1_000.0)).clamp(0.0, 1.0);
                return SleepTimerAction::FadeGain(ratio);
            }
            self.state = None;
            return SleepTimerAction::PauseNow;
        }

        if st.active
            && st.mode == SleepTimerMode::Minutes
            && st.ends_at_ms.is_some_and(|e| now_ms >= e)
        {
            self.trigger_revision += 1;
            st.active = false;
            st.triggered = true;
            st.trigger_revision = Some(self.trigger_revision);

            if st.finish_current_track && is_playing {
                st.waiting_for_track_end = true;
                return SleepTimerAction::ArmWaitTrackEnd;
            }
            if st.fade_seconds > 0 {
                self.fade_deadline_ms = Some(now_ms + i64::from(st.fade_seconds) * 1_000);
                return SleepTimerAction::FadeGain(1.0);
            }
            self.state = None;
            return SleepTimerAction::PauseNow;
        }

        SleepTimerAction::None
    }

    /// Handles a natural `track_end` or `queue_end` boundary occurring at `occurred_at_ms`.
    pub fn on_boundary(&mut self, is_queue_end: bool, occurred_at_ms: i64) -> SleepTimerAction {
        if occurred_at_ms < self.armed_at_ms {
            return SleepTimerAction::None;
        }
        let Some(ref mut st) = self.state else {
            return SleepTimerAction::None;
        };

        if st.waiting_for_track_end {
            st.waiting_for_track_end = false;
            if st.fade_seconds > 0 {
                self.fade_deadline_ms = Some(occurred_at_ms + i64::from(st.fade_seconds) * 1_000);
                return SleepTimerAction::FadeGain(1.0);
            }
            self.state = None;
            return SleepTimerAction::PauseNow;
        }

        let matches_mode = match st.mode {
            SleepTimerMode::TrackEnd => true,
            SleepTimerMode::QueueEnd => is_queue_end,
            SleepTimerMode::Minutes => false,
        };
        if st.active && matches_mode {
            self.trigger_revision += 1;
            st.active = false;
            st.triggered = true;
            st.trigger_revision = Some(self.trigger_revision);
            if st.fade_seconds > 0 {
                self.fade_deadline_ms = Some(occurred_at_ms + i64::from(st.fade_seconds) * 1_000);
                return SleepTimerAction::FadeGain(1.0);
            }
            self.state = None;
            return SleepTimerAction::PauseNow;
        }

        SleepTimerAction::None
    }
}

// =========================================================================
// 3. Durable Session & Queue Workspace Stores
// =========================================================================

/// Reference binding playback session to a SQLite-backed library queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPlaybackQueueReference {
    /// Queue ID in `twilight.sqlite`.
    pub id: String,
    /// Queue revision at snapshot time.
    pub revision: i64,
    /// Active occurrence `entry_id`.
    pub entry_id: String,
    /// 0-based active index.
    pub index: usize,
}

/// Persisted `playback-session.json` v1 envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSessionDocument {
    /// Envelope version (`1`).
    pub version: u8,
    /// ISO-8601 / timestamp string.
    pub saved_at: String,
    /// Active resume policy when saved.
    pub mode: PlaybackResumeMode,
    /// Active play mode.
    pub play_mode: PlaybackOrderMode,
    /// Active track ID.
    pub track_id: String,
    /// Playhead position in seconds.
    pub position: f64,
    /// SQLite queue reference.
    pub library_queue: Option<LibraryPlaybackQueueReference>,
    /// Active armed sleep timer if any.
    pub sleep_timer: Option<SleepTimerState>,
}

/// Named saved queue session stored in `queue-workspace.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedQueueSession {
    /// Unique session ID.
    pub id: String,
    /// User-facing session label.
    pub name: String,
    /// Creation timestamp (epoch ms).
    pub created_at_ms: i64,
    /// Update timestamp (epoch ms).
    pub updated_at_ms: i64,
    /// Play mode bound to this session.
    pub play_mode: PlaybackOrderMode,
    /// Playhead position (seconds).
    pub position: f64,
    /// Reference to cloned durable SQLite queue.
    pub library_queue: LibraryPlaybackQueueReference,
}

/// Actual played-track history entry (`MAX_PLAYBACK_ORDER_ENTRIES = 200`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackOrderEntry {
    /// History entry ID.
    pub id: String,
    /// Epoch ms when playback actually started.
    pub played_at_ms: i64,
    /// Track ID.
    pub track_id: String,
    /// Track title snapshot.
    pub title: String,
    /// Track artist snapshot.
    pub artist: String,
    /// Active play mode at start time.
    pub play_mode: PlaybackOrderMode,
}

/// `queue-workspace.json` document persisting up to 20 named queue sessions and 200 played records.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueWorkspaceDocument {
    /// Schema version (`1`).
    pub version: u8,
    /// Saved named queue sessions (`<= 20`).
    pub sessions: Vec<NamedQueueSession>,
    /// Actual playback order log (`<= 200`).
    pub history: Vec<PlaybackOrderEntry>,
}

impl Default for QueueWorkspaceDocument {
    fn default() -> Self {
        Self {
            version: 1,
            sessions: Vec::new(),
            history: Vec::new(),
        }
    }
}

/// Atomic repository for `playback-session.json` and `queue-workspace.json`.
pub struct PlaybackWorkspacePersistence {
    session_path: PathBuf,
    workspace_path: PathBuf,
}

impl PlaybackWorkspacePersistence {
    const SESSION_OPTS: JsonFileOptions<'static> = JsonFileOptions {
        label: "playback-session.json",
        max_bytes: MAX_PLAYBACK_JSON_BYTES,
    };
    const WORKSPACE_OPTS: JsonFileOptions<'static> = JsonFileOptions {
        label: "queue-workspace.json",
        max_bytes: MAX_PLAYBACK_JSON_BYTES,
    };

    /// Creates a persistence handle pointing to `session_path` and `workspace_path`.
    pub fn new(session_path: impl AsRef<Path>, workspace_path: impl AsRef<Path>) -> Self {
        Self {
            session_path: session_path.as_ref().to_path_buf(),
            workspace_path: workspace_path.as_ref().to_path_buf(),
        }
    }

    /// Loads `playback-session.json` (recovering `.bak` if corrupt).
    pub fn load_session(&self) -> CoreResult<Option<PlaybackSessionDocument>> {
        match load_json_file_with_backup::<PlaybackSessionDocument, _>(
            &self.session_path,
            Self::SESSION_OPTS,
            |v| v.version == 1 && !v.track_id.is_empty(),
        )? {
            JsonFileLoadResult::Missing => Ok(None),
            JsonFileLoadResult::Loaded(s) | JsonFileLoadResult::Recovered { value: s, .. } => {
                Ok(Some(s))
            }
        }
    }

    /// Writes `playback-session.json` atomically.
    pub fn save_session(&self, doc: &PlaybackSessionDocument) -> CoreResult<()> {
        write_json_value_atomic(&self.session_path, doc, Self::SESSION_OPTS, |_| true)?;
        Ok(())
    }

    /// Removes `playback-session.json` and its backup envelope cleanly.
    pub fn clear_session(&self) {
        twilight_media::atomic_json::clear_json_file_artifacts(&self.session_path);
    }

    /// Loads `queue-workspace.json` (or default empty document).
    pub fn load_workspace(&self) -> CoreResult<QueueWorkspaceDocument> {
        let mut doc = match load_json_file_with_backup::<QueueWorkspaceDocument, _>(
            &self.workspace_path,
            Self::WORKSPACE_OPTS,
            |v| v.version == 1,
        )? {
            JsonFileLoadResult::Missing => QueueWorkspaceDocument::default(),
            JsonFileLoadResult::Loaded(w) | JsonFileLoadResult::Recovered { value: w, .. } => w,
        };
        doc.sessions.truncate(MAX_QUEUE_SESSIONS);
        doc.history.truncate(MAX_PLAYBACK_ORDER_ENTRIES);
        Ok(doc)
    }

    /// Persists `queue-workspace.json` atomically enforcing `20` session and `200` history limits.
    pub fn save_workspace(&self, doc: &QueueWorkspaceDocument) -> CoreResult<()> {
        let mut bounded = doc.clone();
        bounded.version = 1;
        bounded.sessions.truncate(MAX_QUEUE_SESSIONS);
        bounded.history.truncate(MAX_PLAYBACK_ORDER_ENTRIES);
        write_json_value_atomic(&self.workspace_path, &bounded, Self::WORKSPACE_OPTS, |_| {
            true
        })?;
        Ok(())
    }
}

// =========================================================================
// 4. PlaybackCoordinator
// =========================================================================

/// Snapshot of active queue & transport state exposed by [`PlaybackCoordinator`].
#[derive(Debug, Clone)]
pub struct PlaybackCoordinatorState {
    /// Current 2-slot active+next queue window.
    pub window: Option<QueuePlaybackWindow>,
    /// Active play mode.
    pub play_mode: PlaybackOrderMode,
    /// Current clock snapshot.
    pub clock: PlaybackClockSnapshot,
    /// Active software volume preference (`0.0..=volume_ceiling`).
    pub volume: f64,
    /// Effective hardware/temporary gain factor applied for sleep fades (`1.0` normal).
    pub sleep_fade_gain: f64,
    /// Active sleep timer state, if armed or fading.
    pub sleep_timer: Option<SleepTimerState>,
}

/// Optional native `tae` subsystems bound into [`PlaybackCoordinator`].
pub struct NativeAudioStack {
    /// Shared native engine instance.
    pub engine: Arc<Engine>,
    /// Output device & hotplug router.
    pub router: Arc<OutputRouter>,
    /// Unified DSP graph orchestrator.
    pub dsp: Arc<DspOrchestrator>,
    /// Equal-loudness A/B audition controller.
    pub audition: Arc<DspAuditionManager>,
    /// Demand-counted spectrum/waveform visualization tap.
    pub vis_tap: Arc<VisualizationTap>,
    /// Multi-worker offline loudness/BPM analysis pool.
    pub analysis_pool: Arc<AudioAnalysisPool>,
    /// AutoMix AI transition coordinator.
    pub automix: Arc<TwilightAutoMixCoordinator>,
}

impl NativeAudioStack {
    /// Initializes a live native audio stack backed by `engine` (`tae::Engine`).
    pub fn from_engine(engine: Arc<Engine>) -> Self {
        let router = Arc::new(OutputRouter::new((*engine).clone()));
        let vst3 = Arc::new(Vst3CatalogService::new(Vec::new()));
        let dsp = Arc::new(DspOrchestrator::new((*engine).clone(), vst3));
        let audition = Arc::new(DspAuditionManager::new(Arc::clone(&dsp), (*engine).clone()));
        let vis_tap = Arc::new(VisualizationTap::new((*engine).clone()));
        let analysis_pool = Arc::new(AudioAnalysisPool::new(AnalysisPoolConfig::default()));
        let automix = Arc::new(TwilightAutoMixCoordinator::new(
            (*engine).clone(),
            Arc::clone(&analysis_pool),
            None,
        ));
        Self {
            engine,
            router,
            dsp,
            audition,
            vis_tap,
            analysis_pool,
            automix,
        }
    }
}

/// Top-level coordinator unifying `LibraryNativeQueueMaintainer`, `PlaybackSessionClock`,
/// `SleepTimerController`, `NativeAudioStack` (`tae`), and durable workspace/session storage.
pub struct PlaybackCoordinator {
    db: TwilightDb,
    native: Option<NativeAudioStack>,
    persistence: PlaybackWorkspacePersistence,
    maintainer: Mutex<Option<LibraryNativeQueueMaintainer>>,
    play_mode: RwLock<PlaybackOrderMode>,
    clock: Mutex<PlaybackSessionClock>,
    sleep_timer: Mutex<SleepTimerController>,
    workspace: Mutex<QueueWorkspaceDocument>,
    volume: RwLock<f64>,
    volume_ceiling: RwLock<f64>,
    sleep_fade_gain: RwLock<f64>,
    previous_action: RwLock<PreviousButtonAction>,
}

impl PlaybackCoordinator {
    /// Constructs a [`PlaybackCoordinator`], optionally wiring a live [`NativeAudioStack`].
    pub fn new(
        db: TwilightDb,
        native: Option<NativeAudioStack>,
        persistence: PlaybackWorkspacePersistence,
        settings: &AppSettings,
    ) -> CoreResult<Self> {
        let now = now_epoch_ms();
        let workspace = persistence.load_workspace().unwrap_or_default();
        Ok(Self {
            db,
            native,
            persistence,
            maintainer: Mutex::new(None),
            play_mode: RwLock::new(settings.play_mode),
            clock: Mutex::new(PlaybackSessionClock::new(now)),
            sleep_timer: Mutex::new(SleepTimerController::new()),
            workspace: Mutex::new(workspace),
            volume: RwLock::new(settings.software_volume),
            volume_ceiling: RwLock::new(settings.audio_device_profiles.volume_ceiling),
            sleep_fade_gain: RwLock::new(1.0),
            previous_action: RwLock::new(settings.previous_button_action),
        })
    }

    /// Synchronizes coordinator preferences (`play_mode`, `volume_ceiling`, `previous_button_action`).
    pub fn apply_settings(&self, settings: &AppSettings) {
        *self.volume_ceiling.write() = settings.audio_device_profiles.volume_ceiling;
        *self.previous_action.write() = settings.previous_button_action;
        let clamped = settings
            .software_volume
            .clamp(0.0, settings.audio_device_profiles.volume_ceiling);
        *self.volume.write() = clamped;
        if let Some(ref stack) = self.native {
            let eff = clamped * *self.sleep_fade_gain.read();
            let _ = stack.engine.set_volume(eff);
        }
    }

    /// Creates a new SQLite queue from `items`, binds the 2-slot maintainer, feeds `[current, next]`
    /// to `tae::Engine` (if connected), and starts playback if `auto_play` is `true`.
    pub fn load_tracks(
        &self,
        items: &[QueueInsertItem],
        start_index: usize,
        play_mode: PlaybackOrderMode,
        source_kind: &str,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let q_order = match play_mode {
            PlaybackOrderMode::Shuffle => QueueOrder::Shuffle,
            _ => QueueOrder::Original,
        };
        let q_mode = to_queue_play_mode(play_mode);
        let q_snap = create_library_queue(
            &self.db,
            None,
            items,
            q_order,
            Some(q_mode),
            Some(start_index),
            source_kind,
            None,
        )?;
        self.bind_queue(&q_snap.id, play_mode, auto_play, 0.0)
    }

    /// Binds an existing SQLite queue ID and synchronizes the 2-slot active+next window.
    pub fn bind_queue(
        &self,
        queue_id: &str,
        play_mode: PlaybackOrderMode,
        auto_play: bool,
        start_position_sec: f64,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let maint = LibraryNativeQueueMaintainer::bind(&self.db, queue_id)?;
        let win = maint.current_window().cloned();
        *self.maintainer.lock() = Some(maint);
        *self.play_mode.write() = play_mode;

        let now = now_epoch_ms();
        if let Some(ref w) = win
            && let Some(ref cur) = w.current
        {
            let dur = cur.track.as_ref().map(|t| t.duration).unwrap_or(0.0);
            let next_state = if auto_play {
                PlaybackTransportState::Playing
            } else {
                PlaybackTransportState::Paused
            };
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: cur.track_id.clone(),
                    position: start_position_sec,
                    duration: Some(dur),
                    rate: Some(1.0),
                    state: Some(next_state),
                },
                now,
            );
            self.record_played_entry(cur, play_mode, now);
            self.sync_native_window(w, play_mode, auto_play, start_position_sec)?;
        } else {
            self.clock.lock().reset(now);
            if let Some(ref stack) = self.native {
                let _ = stack.engine.stop();
            }
        }

        Ok(self.state_with_window(win))
    }

    /// Starts or resumes playback on the bound active track.
    pub fn play(&self) -> CoreResult<PlaybackCoordinatorState> {
        let now = now_epoch_ms();
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        if let Some(ref w) = win
            && let Some(ref cur) = w.current
        {
            let pos = self.clock.lock().snapshot().position;
            self.clock
                .lock()
                .set_transport(PlaybackTransportState::Playing, None, now);
            if let Some(ref stack) = self.native {
                let src = resolve_entry_source(cur);
                stack.engine.play(&src, pos)?;
            }
        }
        Ok(self.state_with_window(win))
    }

    /// Pauses active playback keeping the current playhead anchored.
    pub fn pause(&self) -> CoreResult<PlaybackCoordinatorState> {
        let now = now_epoch_ms();
        self.clock
            .lock()
            .set_transport(PlaybackTransportState::Paused, None, now);
        if let Some(ref stack) = self.native {
            stack.engine.pause()?;
        }
        Ok(self.snapshot())
    }

    /// Stops playback and resets the clock to `0.0s` `Idle`.
    pub fn stop(&self) -> CoreResult<PlaybackCoordinatorState> {
        let now = now_epoch_ms();
        self.clock.lock().reset(now);
        self.sleep_timer.lock().cancel();
        *self.sleep_fade_gain.write() = 1.0;
        if let Some(ref stack) = self.native {
            stack.engine.stop()?;
        }
        Ok(self.snapshot())
    }

    /// Seeks to `position_sec` within the current track.
    pub fn seek(&self, position_sec: f64) -> CoreResult<PlaybackCoordinatorState> {
        let now = now_epoch_ms();
        self.clock.lock().seek(position_sec.max(0.0), None, now);
        if let Some(ref stack) = self.native {
            stack.engine.seek(position_sec.max(0.0))?;
        }
        Ok(self.snapshot())
    }

    /// Jumps to the next entry in the SQLite queue and rebinds the 2-slot native window.
    pub fn next(&self, auto_play: bool) -> CoreResult<PlaybackCoordinatorState> {
        self.step_queue(1, auto_play)
    }

    /// Jumps to the previous entry OR restarts the current track if elapsed > `3.0s` and
    /// `PreviousButtonAction::Restart` is active.
    pub fn previous(&self, auto_play: bool) -> CoreResult<PlaybackCoordinatorState> {
        let now = now_epoch_ms();
        let cur_pos = self.clock.lock().position_at(now);
        if *self.previous_action.read() == PreviousButtonAction::Restart
            && cur_pos > PREVIOUS_RESTART_THRESHOLD_SECONDS
        {
            return self.seek(0.0);
        }
        self.step_queue(-1, auto_play)
    }

    /// Handles natural EOF transition via `LibraryNativeQueueMaintainer` and sleep timer boundary.
    pub fn on_track_ended(&self) -> CoreResult<(PlaybackCoordinatorState, bool)> {
        let now = now_epoch_ms();
        let mode = *self.play_mode.read();
        let (win, reached_end) = {
            let mut guard = self.maintainer.lock();
            let Some(maint) = guard.as_mut() else {
                return Ok((self.snapshot(), true));
            };
            maint.on_track_ended(&self.db)?
        };

        let timer_act = self.sleep_timer.lock().on_boundary(reached_end, now);
        match timer_act {
            SleepTimerAction::PauseNow => {
                if !reached_end && let Some(ref cur) = win.current {
                    let dur = cur.track.as_ref().map(|t| t.duration).unwrap_or(0.0);
                    self.clock.lock().begin(
                        PlaybackClockTransition {
                            track_id: cur.track_id.clone(),
                            position: 0.0,
                            duration: Some(dur),
                            rate: Some(1.0),
                            state: Some(PlaybackTransportState::Paused),
                        },
                        now,
                    );
                    self.sync_native_window(&win, mode, false, 0.0)?;
                    if let Some(ref stack) = self.native {
                        let _ = stack.engine.pause();
                    }
                    return Ok((self.state_with_window(Some(win)), true));
                }
                let st = self.pause()?;
                return Ok((st, true));
            }
            SleepTimerAction::FadeGain(g) => {
                self.apply_sleep_fade_gain(g);
            }
            _ => {}
        }

        if reached_end {
            self.clock
                .lock()
                .set_transport(PlaybackTransportState::Ended, None, now);
            return Ok((self.state_with_window(Some(win)), true));
        }

        if let Some(ref cur) = win.current {
            let dur = cur.track.as_ref().map(|t| t.duration).unwrap_or(0.0);
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: cur.track_id.clone(),
                    position: 0.0,
                    duration: Some(dur),
                    rate: Some(1.0),
                    state: Some(PlaybackTransportState::Playing),
                },
                now,
            );
            self.record_played_entry(cur, mode, now);
            self.sync_native_window(&win, mode, true, 0.0)?;
        }
        Ok((self.state_with_window(Some(win)), false))
    }

    /// Switches playback order mode (`sequential`, `listLoop`, `repeat`, `shuffle`, `heart`).
    pub fn set_play_mode(&self, mode: PlaybackOrderMode) -> CoreResult<PlaybackCoordinatorState> {
        *self.play_mode.write() = mode;
        let q_order = match mode {
            PlaybackOrderMode::Shuffle => QueueOrder::Shuffle,
            _ => QueueOrder::Original,
        };
        let q_mode = to_queue_play_mode(mode);

        let win = {
            let mut guard = self.maintainer.lock();
            if let Some(maint) = guard.as_mut() {
                let revision = maint.rebind_window(&self.db)?.queue.revision;
                let queue_id = maint.queue_id().to_string();
                let _ = edit_library_queue(
                    &self.db,
                    &queue_id,
                    revision,
                    LibraryQueueEdit::Mode {
                        play_mode: Some(q_mode),
                        order: q_order,
                    },
                )?;
                let next_win = maint.rebind_window(&self.db)?.clone();
                if let Some(ref stack) = self.native {
                    stack.engine.set_play_mode(to_native_play_mode_str(mode))?;
                    let playing =
                        self.clock.lock().snapshot().state == PlaybackTransportState::Playing;
                    let pos = self.clock.lock().snapshot().position;
                    let _ = self.sync_native_window(&next_win, mode, playing, pos);
                }
                Some(next_win)
            } else {
                None
            }
        };
        Ok(self.state_with_window(win))
    }

    /// Sets user master volume clamped `[0.0, volume_ceiling]`.
    pub fn set_volume(&self, volume: f64) -> CoreResult<f64> {
        let ceiling = *self.volume_ceiling.read();
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, ceiling)
        } else {
            0.0
        };
        *self.volume.write() = clamped;
        if let Some(ref stack) = self.native {
            let eff = clamped * *self.sleep_fade_gain.read();
            stack.engine.set_volume(eff)?;
        }
        Ok(clamped)
    }

    /// Configures sleep timer countdown/boundary.
    pub fn configure_sleep_timer(
        &self,
        mode: SleepTimerMode,
        minutes: u32,
        settings: SleepTimerSettings,
        finish_current_track: bool,
    ) -> SleepTimerState {
        self.sleep_timer.lock().configure(
            mode,
            minutes,
            settings,
            finish_current_track,
            now_epoch_ms(),
        )
    }

    /// Cancels sleep timer and restores full volume gain.
    pub fn cancel_sleep_timer(&self) {
        self.sleep_timer.lock().cancel();
        self.apply_sleep_fade_gain(1.0);
    }

    /// Advances sleep timer & presentation clock on periodic UI/host tick (`~250ms–1s`).
    pub fn tick(&self, now_ms: i64) -> CoreResult<PlaybackCoordinatorState> {
        let is_playing = {
            let mut clk = self.clock.lock();
            let _ = clk.estimate(now_ms);
            matches!(
                clk.snapshot().state,
                PlaybackTransportState::Playing | PlaybackTransportState::Loading
            )
        };
        let act = self.sleep_timer.lock().tick(now_ms, is_playing);
        match act {
            SleepTimerAction::FadeGain(ratio) => self.apply_sleep_fade_gain(ratio),
            SleepTimerAction::PauseNow => {
                self.apply_sleep_fade_gain(1.0);
                return self.pause();
            }
            SleepTimerAction::ArmWaitTrackEnd => {
                if let Some(ref stack) = self.native {
                    let _ = stack.engine.set_pause_at_track_end(true);
                }
            }
            SleepTimerAction::None => {}
        }
        Ok(self.snapshot())
    }

    /// Saves current playback state & SQLite queue reference according to `PlaybackResumeMode`.
    pub fn save_playback_session(&self, mode: PlaybackResumeMode) -> CoreResult<()> {
        if mode == PlaybackResumeMode::Off {
            self.persistence.clear_session();
            return Ok(());
        }
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        let Some(w) = win else {
            return Ok(());
        };
        let Some(ref cur) = w.current else {
            return Ok(());
        };
        let pos = match mode {
            PlaybackResumeMode::TrackAndPosition => self.clock.lock().position_at(now_epoch_ms()),
            _ => 0.0,
        };
        let doc = PlaybackSessionDocument {
            version: 1,
            saved_at: now_epoch_ms().to_string(),
            mode,
            play_mode: *self.play_mode.read(),
            track_id: cur.track_id.clone(),
            position: pos,
            library_queue: Some(LibraryPlaybackQueueReference {
                id: w.queue.id,
                revision: w.queue.revision,
                entry_id: cur.entry_id.clone(),
                index: cur.position,
            }),
            sleep_timer: self.sleep_timer.lock().state().cloned(),
        };
        self.persistence.save_session(&doc)
    }

    /// Restores saved session (`track` or `trackAndPosition`) paused at target position.
    pub fn restore_playback_session(
        &self,
        mode: PlaybackResumeMode,
    ) -> CoreResult<Option<PlaybackCoordinatorState>> {
        if mode == PlaybackResumeMode::Off {
            return Ok(None);
        }
        let Some(doc) = self.persistence.load_session()? else {
            return Ok(None);
        };
        let Some(qref) = doc.library_queue else {
            return Ok(None);
        };
        let target_pos = match mode {
            PlaybackResumeMode::TrackAndPosition => doc.position,
            _ => 0.0,
        };
        let st = self.bind_queue(&qref.id, doc.play_mode, false, target_pos)?;
        Ok(Some(st))
    }

    /// Clones active SQLite queue into a durable [`NamedQueueSession`] in `queue-workspace.json`.
    pub fn save_named_queue_session(&self, name: &str) -> CoreResult<NamedQueueSession> {
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned())
            .ok_or_else(|| CoreError::NotFound("no active queue bound".to_string()))?;
        let cur = win
            .current
            .ok_or_else(|| CoreError::NotFound("active queue is empty".to_string()))?;
        let cloned = clone_library_queue(&self.db, &win.queue.id, None)?;
        let now = now_epoch_ms();
        let session = NamedQueueSession {
            id: Uuid::new_v4().to_string(),
            name: name.trim().to_string(),
            created_at_ms: now,
            updated_at_ms: now,
            play_mode: *self.play_mode.read(),
            position: self.clock.lock().position_at(now),
            library_queue: LibraryPlaybackQueueReference {
                id: cloned.id,
                revision: cloned.revision,
                entry_id: cur.entry_id,
                index: cur.position,
            },
        };
        let mut ws = self.workspace.lock();
        ws.sessions.insert(0, session.clone());
        ws.sessions.truncate(MAX_QUEUE_SESSIONS);
        self.persistence.save_workspace(&ws)?;
        Ok(session)
    }

    /// Routes a new audio output config via `tae::OutputRouter`.
    pub fn apply_output_config(&self, config: OutputConfig) -> CoreResult<OutputRouteOutcome> {
        let Some(ref stack) = self.native else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.router.apply_output_config(config).map_err(Into::into)
    }

    /// Applies DSP processing settings & graph atomically via `tae::DspOrchestrator`.
    pub fn apply_dsp_state(
        &self,
        processing: AudioProcessingSettings,
        graph: DspGraphConfig,
        wait_ack: bool,
    ) -> CoreResult<DspGraphStatus> {
        let Some(ref stack) = self.native else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack
            .dsp
            .apply_state(processing, graph, wait_ack)
            .map_err(Into::into)
    }

    /// Starts equal-loudness A/B audition on `DspAuditionManager`.
    pub fn start_dsp_audition(
        &self,
        source: &str,
        start_seconds: f64,
        end_seconds: f64,
        processing: AudioProcessingSettings,
        graph: DspGraphConfig,
        crossfade_ms: u32,
    ) -> CoreResult<AuditionStatus> {
        let Some(ref stack) = self.native else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack
            .audition
            .measure_and_calibrate(
                source,
                start_seconds,
                end_seconds,
                processing,
                graph,
                crossfade_ms,
            )
            .map_err(Into::into)
    }

    /// Switches A/B audition branch (`A` dry reference vs `B` processed).
    pub fn select_audition_branch(&self, branch: AuditionBranch) -> CoreResult<AuditionStatus> {
        let Some(ref stack) = self.native else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.audition.select(branch).map_err(Into::into)
    }

    /// Ends A/B audition (`keep_processed = true` commits candidate graph).
    pub fn end_dsp_audition(&self, keep_processed: bool) -> CoreResult<AuditionStatus> {
        let Some(ref stack) = self.native else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.audition.end(keep_processed).map_err(Into::into)
    }

    /// Acquires a demand-counted spectrum/waveform visualization lease (`TAE_SetVisualizationDemand`).
    pub fn acquire_visualization_lease(&self) -> CoreResult<VisualizationLease> {
        let Some(ref stack) = self.native else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.vis_tap.acquire().map_err(Into::into)
    }

    /// Samples spectrum/waveform visualization frame from `VisualizationTap`.
    pub fn sample_visualization(
        &self,
        options: &VisualizationOptions,
    ) -> CoreResult<VisualizationData> {
        let Some(ref stack) = self.native else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.vis_tap.capture(options).map_err(Into::into)
    }

    /// Triggers AutoMix 6-step transition analysis between current and next 2-slot items.
    pub fn prepare_automix_transition(
        &self,
        mode: AutoMixMode,
        allow_stem_enhancement: bool,
    ) -> CoreResult<Option<AutoMixPipelineOutcome>> {
        let Some(ref stack) = self.native else {
            return Ok(None);
        };
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        let Some(w) = win else {
            return Ok(None);
        };
        let (Some(cur), Some(nxt)) = (w.current.as_ref(), w.next.as_ref()) else {
            return Ok(None);
        };
        let cur_item = build_tae_queue_item(&self.db, cur);
        let nxt_item = build_tae_queue_item(&self.db, nxt);
        let outcome =
            stack
                .automix
                .prepare_transition(mode, &cur_item, &nxt_item, allow_stem_enhancement)?;
        Ok(Some(outcome))
    }

    /// Reads current coordinator state snapshot.
    pub fn snapshot(&self) -> PlaybackCoordinatorState {
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        self.state_with_window(win)
    }

    /// Returns a copy of played-order history (`<= 200`).
    pub fn playback_order_history(&self) -> Vec<PlaybackOrderEntry> {
        self.workspace.lock().history.clone()
    }

    /// Returns saved named queue workspace sessions (`<= 20`).
    pub fn named_queue_sessions(&self) -> Vec<NamedQueueSession> {
        self.workspace.lock().sessions.clone()
    }

    /// Exposes the attached [`NativeAudioStack`] when connected to `tae::Engine`.
    pub fn native(&self) -> Option<&NativeAudioStack> {
        self.native.as_ref()
    }

    /// Registers or clears a custom `tae::InputProvider` on the connected `tae::Engine`.
    pub fn set_input_provider(&self, provider: Option<Arc<dyn InputProvider>>) -> CoreResult<()> {
        if let Some(ref stack) = self.native {
            stack.engine.set_input_provider(provider)?;
        }
        Ok(())
    }

    /// Appends `items` to the active queue (creating a manual queue if none is bound),
    /// optionally starting playback on the first inserted item when `play_first` is true.
    pub fn enqueue_items(
        &self,
        items: &[QueueInsertItem],
        play_first: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if items.is_empty() {
            return Ok(self.snapshot());
        }
        let play_mode = *self.play_mode.read();
        let has_queue = self.maintainer.lock().is_some();
        if !has_queue {
            return self.load_tracks(items, 0, play_mode, "manual", play_first);
        }

        let (win, inserted_first_track) = {
            let mut guard = self.maintainer.lock();
            let maint = guard
                .as_mut()
                .ok_or_else(|| CoreError::NotFound("no active queue bound".to_string()))?;
            let q_id = maint.queue_id().to_string();
            let cur_snap = maint.rebind_window(&self.db)?.queue.clone();
            let old_total = cur_snap.total;
            let res = edit_library_queue(
                &self.db,
                &q_id,
                cur_snap.revision,
                LibraryQueueEdit::Insert {
                    items: items.to_vec(),
                    before_entry_id: None,
                    after_entry_id: None,
                    preserve_duplicates: true,
                    is_extension: false,
                },
            )?;
            let mut next_win = maint.rebind_window(&self.db)?.clone();
            let mut jump_entry = None;
            if play_first
                && let Ok(page) = read_queue_page(&self.db, &q_id, old_total, 1)
                && let Some(first_inserted) = page.items.first()
            {
                let _ = edit_library_queue(
                    &self.db,
                    &q_id,
                    res.queue.revision,
                    LibraryQueueEdit::Select {
                        entry_id: first_inserted.entry_id.clone(),
                    },
                )?;
                next_win = maint.rebind_window(&self.db)?.clone();
                jump_entry = next_win.current.clone();
            }
            (next_win, jump_entry)
        };

        if let Some(ref cur) = inserted_first_track {
            let now = now_epoch_ms();
            let dur = entry_duration_seconds(cur);
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: cur.track_id.clone(),
                    position: 0.0,
                    duration: Some(dur),
                    rate: Some(1.0),
                    state: Some(PlaybackTransportState::Playing),
                },
                now,
            );
            self.record_played_entry(cur, play_mode, now);
            self.sync_native_window(&win, play_mode, true, 0.0)?;
        } else if let Some(ref stack) = self.native
            && let Some(ref nxt) = win.next
            && let Ok(ps) = stack.engine.queue_state()
            && ps.size <= 1
        {
            let _ = stack
                .engine
                .append_queue_items(&[build_tae_queue_item(&self.db, nxt)]);
        }

        Ok(self.state_with_window(Some(win)))
    }

    /// Selects queue item at `index` (optionally verifying `expected_revision`) and syncs native playback.
    pub fn jump_to_queue_index(
        &self,
        index: usize,
        expected_revision: Option<i64>,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let mode = *self.play_mode.read();
        let now = now_epoch_ms();
        let win = {
            let mut guard = self.maintainer.lock();
            let maint = guard
                .as_mut()
                .ok_or_else(|| CoreError::NotFound("no active queue bound".to_string()))?;
            let q_id = maint.queue_id().to_string();
            let page = read_queue_page(&self.db, &q_id, index, 1)?;
            if let Some(rev) = expected_revision
                && page.queue.revision != rev
            {
                return Err(CoreError::Conflict(format!(
                    "queue revision mismatch: expected {rev}, got {}",
                    page.queue.revision
                )));
            }
            let target = page
                .items
                .first()
                .ok_or_else(|| CoreError::NotFound(format!("queue index {index} out of bounds")))?;
            let _ = edit_library_queue(
                &self.db,
                &q_id,
                page.queue.revision,
                LibraryQueueEdit::Select {
                    entry_id: target.entry_id.clone(),
                },
            )?;
            maint.rebind_window(&self.db)?.clone()
        };

        if let Some(ref cur) = win.current {
            let dur = entry_duration_seconds(cur);
            let next_state = if auto_play {
                PlaybackTransportState::Playing
            } else {
                PlaybackTransportState::Paused
            };
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: cur.track_id.clone(),
                    position: 0.0,
                    duration: Some(dur),
                    rate: Some(1.0),
                    state: Some(next_state),
                },
                now,
            );
            self.record_played_entry(cur, mode, now);
            self.sync_native_window(&win, mode, auto_play, 0.0)?;
        }
        Ok(self.state_with_window(Some(win)))
    }

    /// Removes queue item at `index` (optionally verifying `expected_revision`).
    pub fn remove_queue_index(
        &self,
        index: usize,
        expected_revision: Option<i64>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let mode = *self.play_mode.read();
        let now = now_epoch_ms();
        let (prev_entry_id, win) = {
            let mut guard = self.maintainer.lock();
            let maint = guard
                .as_mut()
                .ok_or_else(|| CoreError::NotFound("no active queue bound".to_string()))?;
            let q_id = maint.queue_id().to_string();
            let prev_id = maint
                .current_window()
                .and_then(|w| w.current.as_ref())
                .map(|c| c.entry_id.clone());
            let page = read_queue_page(&self.db, &q_id, index, 1)?;
            if let Some(rev) = expected_revision
                && page.queue.revision != rev
            {
                return Err(CoreError::Conflict(format!(
                    "queue revision mismatch: expected {rev}, got {}",
                    page.queue.revision
                )));
            }
            let target = page
                .items
                .first()
                .ok_or_else(|| CoreError::NotFound(format!("queue index {index} out of bounds")))?;
            let _ = edit_library_queue(
                &self.db,
                &q_id,
                page.queue.revision,
                LibraryQueueEdit::Remove {
                    entry_ids: vec![target.entry_id.clone()],
                },
            )?;
            (prev_id, maint.rebind_window(&self.db)?.clone())
        };

        let next_id = win.current.as_ref().map(|c| c.entry_id.clone());
        if next_id != prev_entry_id {
            if let Some(ref cur) = win.current {
                let dur = entry_duration_seconds(cur);
                let playing = self.clock.lock().snapshot().state == PlaybackTransportState::Playing;
                self.clock.lock().begin(
                    PlaybackClockTransition {
                        track_id: cur.track_id.clone(),
                        position: 0.0,
                        duration: Some(dur),
                        rate: Some(1.0),
                        state: Some(if playing {
                            PlaybackTransportState::Playing
                        } else {
                            PlaybackTransportState::Paused
                        }),
                    },
                    now,
                );
                self.sync_native_window(&win, mode, playing, 0.0)?;
            } else {
                self.clock.lock().reset(now);
                if let Some(ref stack) = self.native {
                    let _ = stack.engine.stop();
                }
            }
        }
        Ok(self.state_with_window(Some(win)))
    }

    /// Exposes the underlying `AudioAnalysisPool` when `NativeAudioStack` is wired.
    pub fn analysis_pool(&self) -> Option<&Arc<AudioAnalysisPool>> {
        self.native.as_ref().map(|n| &n.analysis_pool)
    }

    /// Reads live [`PlaybackInfo`] directly from native `tae::Engine` if attached.
    pub fn native_playback_info(&self) -> CoreResult<Option<PlaybackInfo>> {
        let Some(ref stack) = self.native else {
            return Ok(None);
        };
        stack.engine.playback_info().map(Some).map_err(Into::into)
    }

    fn step_queue(&self, direction: i32, auto_play: bool) -> CoreResult<PlaybackCoordinatorState> {
        let now = now_epoch_ms();
        let mode = *self.play_mode.read();
        let wrap = matches!(
            mode,
            PlaybackOrderMode::ListLoop | PlaybackOrderMode::Shuffle
        );
        let win = {
            let mut guard = self.maintainer.lock();
            let Some(maint) = guard.as_mut() else {
                return Ok(self.snapshot());
            };
            let cur_snap = maint.rebind_window(&self.db)?.queue.clone();
            let _ = edit_library_queue(
                &self.db,
                maint.queue_id(),
                cur_snap.revision,
                LibraryQueueEdit::Step { direction, wrap },
            )?;
            maint.rebind_window(&self.db)?.clone()
        };

        if let Some(ref cur) = win.current {
            let dur = cur.track.as_ref().map(|t| t.duration).unwrap_or(0.0);
            let next_state = if auto_play {
                PlaybackTransportState::Playing
            } else {
                PlaybackTransportState::Paused
            };
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: cur.track_id.clone(),
                    position: 0.0,
                    duration: Some(dur),
                    rate: Some(1.0),
                    state: Some(next_state),
                },
                now,
            );
            self.record_played_entry(cur, mode, now);
            self.sync_native_window(&win, mode, auto_play, 0.0)?;
        }
        Ok(self.state_with_window(Some(win)))
    }

    fn sync_native_window(
        &self,
        win: &QueuePlaybackWindow,
        mode: PlaybackOrderMode,
        auto_play: bool,
        start_position_sec: f64,
    ) -> CoreResult<()> {
        let Some(ref stack) = self.native else {
            return Ok(());
        };
        let mut items = Vec::with_capacity(2);
        if let Some(ref cur) = win.current {
            items.push(build_tae_queue_item(&self.db, cur));
        }
        if let Some(ref nxt) = win.next
            && win
                .current
                .as_ref()
                .is_none_or(|c| c.entry_id != nxt.entry_id)
        {
            items.push(build_tae_queue_item(&self.db, nxt));
        }
        if items.is_empty() {
            return Ok(());
        }
        let native_mode = to_native_play_mode_str(mode);
        let rebound = stack
            .engine
            .rebind_queue(&items, 0, native_mode, items.first(), 0)?;
        if !rebound {
            stack.engine.load_queue(&items, 0)?;
            stack.engine.set_play_mode(native_mode)?;
        }
        if auto_play {
            stack.engine.play(&items[0].source, start_position_sec)?;
        } else {
            stack.engine.load(&items[0].source, start_position_sec)?;
        }
        Ok(())
    }

    fn apply_sleep_fade_gain(&self, ratio: f64) {
        let r = ratio.clamp(0.0, 1.0);
        *self.sleep_fade_gain.write() = r;
        if let Some(ref stack) = self.native {
            let eff = *self.volume.read() * r;
            let _ = stack.engine.set_volume(eff);
        }
    }

    fn record_played_entry(&self, entry: &QueueEntryView, mode: PlaybackOrderMode, now_ms: i64) {
        let mut ws = self.workspace.lock();
        let (title, artist) = entry
            .track
            .as_ref()
            .map(|t| (t.title.clone(), t.artist.clone()))
            .unwrap_or_else(|| (entry.track_id.clone(), String::new()));
        ws.history.insert(
            0,
            PlaybackOrderEntry {
                id: Uuid::new_v4().to_string(),
                played_at_ms: now_ms,
                track_id: entry.track_id.clone(),
                title,
                artist,
                play_mode: mode,
            },
        );
        ws.history.truncate(MAX_PLAYBACK_ORDER_ENTRIES);
        let _ = self.persistence.save_workspace(&ws);
    }

    fn state_with_window(&self, window: Option<QueuePlaybackWindow>) -> PlaybackCoordinatorState {
        PlaybackCoordinatorState {
            window,
            play_mode: *self.play_mode.read(),
            clock: self.clock.lock().snapshot().clone(),
            volume: *self.volume.read(),
            sleep_fade_gain: *self.sleep_fade_gain.read(),
            sleep_timer: self.sleep_timer.lock().state().cloned(),
        }
    }
}

fn to_queue_play_mode(mode: PlaybackOrderMode) -> QueuePlayMode {
    match mode {
        PlaybackOrderMode::Sequential | PlaybackOrderMode::Heart => QueuePlayMode::Sequential,
        PlaybackOrderMode::ListLoop => QueuePlayMode::Loop,
        PlaybackOrderMode::Repeat => QueuePlayMode::RepeatOne,
        PlaybackOrderMode::Shuffle => QueuePlayMode::Shuffle,
    }
}

fn to_native_play_mode_str(mode: PlaybackOrderMode) -> &'static str {
    match mode {
        PlaybackOrderMode::Repeat => "repeat",
        PlaybackOrderMode::ListLoop | PlaybackOrderMode::Shuffle => "listLoop",
        PlaybackOrderMode::Sequential | PlaybackOrderMode::Heart => "sequential",
    }
}

fn entry_duration_seconds(entry: &QueueEntryView) -> f64 {
    if let Some(ref tr) = entry.track {
        return tr.duration;
    }
    if let Some(ref raw_snap) = entry.snapshot_json
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_snap)
    {
        if let Some(s) = val
            .get("duration")
            .or_else(|| val.get("durationSeconds"))
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
        {
            return s;
        }
        if let Some(ms) = val
            .get("durationMs")
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
        {
            return ms / 1_000.0;
        }
    }
    0.0
}

fn resolve_entry_source(entry: &QueueEntryView) -> String {
    if let Some(ref tr) = entry.track
        && !tr.portable_path.is_empty()
    {
        return tr.portable_path.clone();
    }
    if let Some(ref raw_snap) = entry.snapshot_json
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_snap)
    {
        for key in ["source", "streamUrl", "url", "portablePath"] {
            if let Some(s) = val
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return s.to_string();
            }
        }
    }
    entry.track_id.clone()
}

#[derive(Default)]
struct HydratedQueueExt {
    replay_gain: Option<TaeReplayGainTags>,
    sacd_source: Option<String>,
}

fn parse_replay_gain_from_value(
    val: &serde_json::Value,
    out: &mut TaeReplayGainTags,
    has_any: &mut bool,
) {
    let pick = |keys: &[&str]| -> Option<f64> {
        for k in keys {
            if let Some(n) = val.get(*k).and_then(|v| v.as_f64())
                && n.is_finite()
            {
                return Some(n);
            }
        }
        None
    };

    if out.track_gain_db.is_none()
        && let Some(v) = pick(&[
            "replayGainTrackGainDb",
            "replayGainTrackDb",
            "trackGainDb",
            "r128TrackGainDb",
        ])
    {
        out.track_gain_db = Some(v);
        *has_any = true;
    }
    if out.album_gain_db.is_none()
        && let Some(v) = pick(&[
            "replayGainAlbumGainDb",
            "replayGainAlbumDb",
            "albumGainDb",
            "r128AlbumGainDb",
        ])
    {
        out.album_gain_db = Some(v);
        *has_any = true;
    }
    if out.track_peak.is_none()
        && let Some(v) = pick(&["replayGainTrackPeak", "trackPeak"])
    {
        out.track_peak = Some(v);
        *has_any = true;
    }
    if out.album_peak.is_none()
        && let Some(v) = pick(&["replayGainAlbumPeak", "albumPeak"])
    {
        out.album_peak = Some(v);
        *has_any = true;
    }
    if out.track_lufs.is_none()
        && let Some(v) = pick(&["trackLufs", "lufsIntegrated"])
    {
        out.track_lufs = Some(v);
        *has_any = true;
    }
}

fn load_queue_ext(db: &TwilightDb, entry: &QueueEntryView) -> HydratedQueueExt {
    let mut ext = HydratedQueueExt::default();
    let mut rg = TaeReplayGainTags::default();
    let mut has_rg = false;

    let track_id = &entry.track_id;
    let file_key = entry.track.as_ref().map(|t| t.file_key.as_str());

    if let Ok((rg_json, src_json, pf_rg)) = db.read(|conn| {
        let te: Option<(Option<String>, Option<String>)> = conn
            .query_row(
                "SELECT replaygain_json, source_payload_json FROM track_ext WHERE track_id = ?1",
                params![track_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let pf: Option<(Option<f64>, Option<f64>, Option<f64>, Option<f64>)> = if let Some(fk) =
            file_key
        {
            conn.query_row(
                "SELECT replaygain_track_db, replaygain_album_db, lufs_integrated, true_peak_db FROM physical_files WHERE file_key = ?1",
                params![fk],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
        } else {
            None
        };
        Ok((
            te.as_ref().and_then(|x| x.0.clone()),
            te.and_then(|x| x.1),
            pf,
        ))
    }) {
        if let Some(raw_rg) = rg_json
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_rg)
        {
            parse_replay_gain_from_value(&val, &mut rg, &mut has_rg);
        }
        if let Some(raw_src) = src_json
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_src)
            && let Some(s) = val["sacdSource"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            ext.sacd_source = Some(s.to_string());
        }
        if let Some((t_db, a_db, lufs, _peak_db)) = pf_rg {
            if rg.track_gain_db.is_none()
                && let Some(v) = t_db
            {
                rg.track_gain_db = Some(v);
                has_rg = true;
            }
            if rg.album_gain_db.is_none()
                && let Some(v) = a_db
            {
                rg.album_gain_db = Some(v);
                has_rg = true;
            }
            if rg.track_lufs.is_none()
                && let Some(v) = lufs
            {
                rg.track_lufs = Some(v);
                has_rg = true;
            }
        }
    }

    if let Some(ref raw_snap) = entry.snapshot_json
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_snap)
    {
        parse_replay_gain_from_value(&val, &mut rg, &mut has_rg);
        if ext.sacd_source.is_none()
            && let Some(s) = val["sacdSource"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            ext.sacd_source = Some(s.to_string());
        }
    }

    if has_rg {
        ext.replay_gain = Some(rg);
    }
    ext
}

/// Converts a SQLite [`QueueEntryView`] (hydrating `track_ext` ReplayGain & SACD sub-track URIs)
/// into a native [`TaeQueueItem`] matching `QueueManager.cpp` expectations.
pub fn build_tae_queue_item(db: &TwilightDb, entry: &QueueEntryView) -> TaeQueueItem {
    let ext = load_queue_ext(db, entry);
    let base_source = resolve_entry_source(entry);
    match entry.track.as_ref() {
        Some(tr) => {
            let source = if let Some(sacd_uri) = ext.sacd_source {
                sacd_uri
            } else if let Some(n) = tr.sacd_iso_track
                && !base_source.contains("?area=")
            {
                format!("{base_source}?area=2ch&track={n}")
            } else {
                base_source
            };
            let cue_start_seconds = tr.cue_start_sec;
            let cue_end_seconds = cue_start_seconds.map(|s| {
                tr.cue_end_sec
                    .unwrap_or_else(|| s + tr.duration.max(0.001))
                    .max(s + 0.001)
            });
            let (rg_track, rg_album, rg_t_peak, rg_a_peak) = ext
                .replay_gain
                .as_ref()
                .map(|rg| {
                    (
                        rg.track_gain_db,
                        rg.album_gain_db,
                        rg.track_peak,
                        rg.album_peak,
                    )
                })
                .unwrap_or((None, None, None, None));

            TaeQueueItem {
                id: entry.entry_id.clone(),
                source,
                title: Some(tr.title.clone()),
                artist: Some(tr.artist.clone()),
                album: Some(tr.album.clone()),
                duration_ms: Some((tr.duration.max(0.0) * 1_000.0).round() as u64),
                duration_seconds: Some(tr.duration),
                cue_range: None,
                cue_start_seconds,
                cue_end_seconds,
                sub_track: None,
                replay_gain: ext.replay_gain,
                replay_gain_track_db: rg_track,
                replay_gain_album_db: rg_album,
                replay_gain_track_peak: rg_t_peak,
                replay_gain_album_peak: rg_a_peak,
            }
        }
        None => {
            let (rg_track, rg_album, rg_t_peak, rg_a_peak) = ext
                .replay_gain
                .as_ref()
                .map(|rg| {
                    (
                        rg.track_gain_db,
                        rg.album_gain_db,
                        rg.track_peak,
                        rg.album_peak,
                    )
                })
                .unwrap_or((None, None, None, None));
            let snap_val = entry
                .snapshot_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
            let snap_str = |key: &str| -> Option<String> {
                snap_val
                    .as_ref()
                    .and_then(|v| v.get(key))
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
            };
            let dur_sec = entry_duration_seconds(entry);
            TaeQueueItem {
                id: entry.entry_id.clone(),
                source: ext.sacd_source.unwrap_or(base_source),
                title: snap_str("title"),
                artist: snap_str("artist"),
                album: snap_str("album"),
                duration_ms: (dur_sec > 0.0).then_some((dur_sec * 1_000.0).round() as u64),
                duration_seconds: (dur_sec > 0.0).then_some(dur_sec),
                replay_gain: ext.replay_gain,
                replay_gain_track_db: rg_track,
                replay_gain_album_db: rg_album,
                replay_gain_track_peak: rg_t_peak,
                replay_gain_album_peak: rg_a_peak,
                ..Default::default()
            }
        }
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
