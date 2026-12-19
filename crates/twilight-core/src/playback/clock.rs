//! Monotonic playback time and native sample validation.

use serde::{Deserialize, Serialize};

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
    /// Position and playback state acknowledged by the selected Cast receiver.
    Receiver,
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

    pub(crate) fn last_observed_position(&self) -> f64 {
        self.last_observed_position
    }

    /// A confirmed receiver sample replaces the local prediction without starting a new epoch.
    pub(super) fn accept_receiver_sample(
        &mut self,
        track_id: String,
        position: f64,
        duration: f64,
        state: PlaybackTransportState,
        now_ms: i64,
    ) -> &PlaybackClockSnapshot {
        self.current.track_id = track_id;
        self.current.position = position.clamp(0., if duration > 0. { duration } else { f64::MAX });
        self.current.duration = duration.max(0.);
        self.current.state = state;
        self.current.source = PlaybackSampleSource::Receiver;
        self.current.sampled_at_ms = now_ms;
        self.current.revision += 1;
        self.current.needs_resync = false;
        self.anchor_position = self.current.position;
        self.anchor_at_ms = now_ms;
        self.last_observed_position = self.current.position;
        self.last_progress_at_ms = now_ms;
        self.transition_at_ms = None;
        &self.current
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
            self.transition_at_ms = Some(now_ms);
            self.transition_guard_until_ms = now_ms.saturating_add(self.transition_guard_ms);
            self.transition_position = self.current.position;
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
                const STARTUP_IDLE_GRACE_MS: i64 = 500;
                let dt_ms = (at - t_at).max(0);
                if dt_ms <= STARTUP_IDLE_GRACE_MS
                    && matches!(
                        self.current.state,
                        PlaybackTransportState::Playing | PlaybackTransportState::Loading
                    )
                    && sample.state == Some(PlaybackTransportState::Idle)
                    && pos <= self.transition_position + self.rewind_tolerance_seconds
                {
                    return PlaybackClockIngestResult {
                        accepted: false,
                        reason: Some(PlaybackClockRejectReason::TransitionMismatch),
                        snapshot: self.current.clone(),
                        advanced: false,
                    };
                }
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
        if interpolating
            && !sample.expected_rewind
            && !rewind
            && next_state == self.current.state
            && sample
                .rate
                .is_none_or(|r| (sanitize_rate(r) - self.current.rate).abs() < 1e-6)
        {
            let behind = self.position_at(at) - pos;
            if behind > 0.0 && advanced {
                // Keep presentation anchor moving smoothly forward without walking backward.
                let dur = sanitize_dur(sample.duration.unwrap_or(self.current.duration));
                if self.current.duration <= 0.0 && dur > 0.0 {
                    self.current.duration = dur;
                    self.current.revision += 1;
                    self.current.sampled_at_ms = at;
                }
                self.last_progress_at_ms = at;
                return PlaybackClockIngestResult {
                    accepted: true,
                    reason: None,
                    snapshot: self.current.clone(),
                    advanced: false,
                };
            }
        }
        if !advanced
            && !rewind
            && interpolating
            && next_state == self.current.state
            && sample
                .rate
                .is_none_or(|r| (sanitize_rate(r) - self.current.rate).abs() < 1e-6)
        {
            let dur = sanitize_dur(sample.duration.unwrap_or(self.current.duration));
            if self.current.duration <= 0.0 && dur > 0.0 {
                self.current.duration = dur;
                self.current.revision += 1;
            }
            self.current.sampled_at_ms = at;
            self.last_progress_at_ms = at;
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
