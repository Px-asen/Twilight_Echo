//! Core playback coordinator: monotonic [`PlaybackSessionClock`], [`SleepTimerController`]
//! (scheduled pause, track-end, linear fade shutdown), `LibraryNativeQueueMaintainer` 2-slot
//! native queue feeder, full `tae` DSP/router/audition/analysis/visualization/AutoMix wiring,
//! and atomic `playback-session.json` & `queue-workspace.json` stores.

#[path = "discovery_station_queue.rs"]
mod discovery_station_queue;
#[path = "playing_volume.rs"]
mod playing_volume;
#[path = "queue_entry_actions.rs"]
mod queue_entry_actions;
pub use queue_entry_actions::QueueEntryAction;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, ReentrantMutex, RwLock};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tae::analysis::{AnalysisPoolConfig, AudioAnalysisPool, VisualizationLease, VisualizationTap};
use tae::automix::{AutoMixPipelineOutcome, TwilightAutoMixCoordinator};
use tae::dsp::{AuditionBranch, AuditionStatus, DspAuditionManager, DspOrchestrator};
use tae::router::{OutputRouteOutcome, OutputRouter};
use tae::types::{
    AudioProcessingSettings, AutoMixMode, DspGraphConfig, DspGraphStatus, OutputConfig,
    PlaybackInfo, PlaybackState, QueueItem as TaeQueueItem, ReplayGainTags as TaeReplayGainTags,
    VisualizationData, VisualizationOptions,
};
use tae::vst3::Vst3CatalogService;
use tae::{Engine, InputProvider};
use twilight_db::TwilightDb;
use twilight_db::identity::get_logical_track_key;
use twilight_db::pool::ReadVersion;
use twilight_db::queue::{
    LibraryNativeQueueMaintainer, LibraryQueueEdit, QueueEntryView, QueueInsertItem, QueueOrder,
    QueuePlayMode, QueuePlaybackWindow, clone_library_queue, create_library_queue,
    edit_library_queue, read_queue_page,
};
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};
use uuid::Uuid;

use crate::analytics::{ListeningEventInput, ListeningStatsService};
use crate::error::{CoreError, CoreResult};
use crate::settings::{
    AppSettings, PlaybackOrderMode, PlaybackResumeMode, PreviousButtonAction, SleepTimerSettings,
};

#[path = "playback_ab_loop.rs"]
mod playback_ab_loop;
pub use playback_ab_loop::{AbLoopMode, AbLoopState};
#[path = "playback_automix.rs"]
mod playback_automix;
pub use playback_automix::AutoMixUiSnapshot;
pub(crate) use playback_automix::normalize_stem_mode;
#[path = "playback_bookmarks.rs"]
mod playback_bookmarks;
pub use playback_bookmarks::{
    BookmarkCommand, BookmarkSelection,
    BookmarkKind, BookmarksState, DEFAULT_LONG_TRACK_RESUME_SECONDS, MAX_BOOKMARK_LABEL_LENGTH,
    MAX_BOOKMARKS, MAX_BOOKMARKS_PER_TRACK, PlaybackBookmark, ResumeOffer,
};
#[path="playing_bpm.rs"]
mod playing_bpm;
#[path="playing_loudnorm.rs"] mod playing_loudnorm;
#[path = "queue_workspace.rs"]
mod workspace_service;
pub use workspace_service::{
    WorkspaceRestoreIssue, WorkspaceRestoreResult, WorkspaceRestoreSources,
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

/// Source-owned stream pages differ in their handling of a decoder rejection.
#[derive(Clone, Copy)]
pub(crate) enum StreamPage { Radio, Podcast { rate: f64 } }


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
    /// Native-only queue reference when no occurrence is selected (including an undoable clear).
    /// Keep the existing selected-occurrence reference contract intact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unselected_queue_id: Option<String>,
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
    pub(crate) fn import_workspace(&self, db: &TwilightDb) -> CoreResult<()> {
        workspace_service::import_native_workspace(db, self)
    }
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
            |v| {
                v.version == 1
                    && (!v.track_id.is_empty()
                        || v.unselected_queue_id
                            .as_ref()
                            .is_some_and(|id| !id.is_empty()))
            },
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
    /// Live stream ICY `StreamTitle` for the current active occurrence, if non-empty.
    pub stream_title: Option<String>,
}

struct SharedPlaybackSnapshot {
    source: Option<Arc<QueuePlaybackWindow>>,
    state: Arc<PlaybackCoordinatorState>,
}

impl SharedPlaybackSnapshot {
    fn matches(&self, source: &Option<Arc<QueuePlaybackWindow>>) -> bool {
        match (&self.source, source) {
            (Some(previous), Some(current)) => Arc::ptr_eq(previous, current),
            (None, None) => true,
            _ => false,
        }
    }
}

fn active_stream_title<'a>(
    window: &Option<QueuePlaybackWindow>,
    title: &'a Option<(String, String)>,
) -> Option<&'a str> {
    let current = window.as_ref()?.current.as_ref()?;
    let (id, title) = title.as_ref()?;
    (current.entry_id == *id).then_some(title.as_str())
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
    /// Discovered/quarantined VST3 plugin catalog.
    pub vst3: Arc<Vst3CatalogService>,
}

fn default_vst3_helper_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.to_path_buf());
        dirs.push(dir.join("resources").join("audio-engine"));
        if let Some(parent) = dir.parent() {
            dirs.push(parent.join("resources").join("audio-engine"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("resources").join("audio-engine"));
    }
    dirs
}

impl NativeAudioStack {
    /// Initializes a live native audio stack backed by `engine` (`tae::Engine`).
    pub fn from_engine(engine: Arc<Engine>) -> Self {
        let router = Arc::new(OutputRouter::new((*engine).clone()));
        let vst3 = Arc::new(Vst3CatalogService::new(default_vst3_helper_search_dirs()));
        let dsp = Arc::new(DspOrchestrator::new((*engine).clone(), Arc::clone(&vst3)));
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
            vst3,
        }
    }
}

/// Top-level coordinator unifying `LibraryNativeQueueMaintainer`, `PlaybackSessionClock`,
/// `SleepTimerController`, `NativeAudioStack` (`tae`), and durable workspace/session storage.
pub struct PlaybackCoordinator {
    pub(crate) cast_route:playback_cast::Route,
    pub(crate) podcast_progress: OnceLock<Arc<crate::hub::podcast_progress::Observer>>,
    db: TwilightDb,
    bpm: playing_bpm::Observer,
    loudnorm: playing_loudnorm::Observer,
    automix: playback_automix::Observer,
    hotplug: Mutex<HotplugPollState>,
    last_engine_generation: AtomicU64,
    observed_native: Mutex<Option<NativePlaybackObservation>>,
    engine_events: Mutex<EngineEventInbox>,
    pub(crate) provider_slots:Arc<crate::hub::provider_audio::Slots>,
    native: OnceLock<NativeAudioStack>,
    input_provider:RwLock<Option<Arc<dyn InputProvider>>>,
    recovery:Mutex<AudioRecoveryState>,
    persistence: PlaybackWorkspacePersistence,
    maintainer: Mutex<Option<LibraryNativeQueueMaintainer>>,
    shared_snapshot: Mutex<Option<SharedPlaybackSnapshot>>,
    /// A rejected radio load stays selected for explicit retry, but cannot replace
    /// the last confirmed on-disk resume queue (CorePlaybackSession::uncertain).
    unconfirmed_radio_queue: Mutex<Option<String>>,
    play_mode: RwLock<PlaybackOrderMode>,
    clock: Mutex<PlaybackSessionClock>,
    sleep_timer: Mutex<SleepTimerController>,
    workspace_error: Mutex<Option<String>>,
    workspace_import_error: Mutex<Option<String>>,
    pending_history: Mutex<Vec<twilight_db::queue_workspace::HistoryEntry>>,
    last_played_entry: Mutex<Option<String>>,
    volume: RwLock<f64>,
    last_audible_volume: RwLock<f64>,
    settings_volume: RwLock<f64>,
    settings_store: OnceLock<std::sync::Weak<crate::settings::SettingsStore>>,
    volume_save: Mutex<Option<(f64,Option<std::time::Instant>)>>,
    volume_ceiling: RwLock<f64>,
    sleep_fade_gain: RwLock<f64>,
    companion_mutes: Mutex<usize>,
    previous_action: RwLock<PreviousButtonAction>,
    resume_mode: RwLock<PlaybackResumeMode>,
    native_window: Mutex<Option<NativeWindowCursor>>,
    transport_serial: ReentrantMutex<()>,
    tone:Mutex<Option<output_edit::TestSession>>,
    route_warning:Mutex<Option<String>>,
    last_device_by_backend:Mutex<std::collections::BTreeMap<String,String>>,
    listening_tracker: Mutex<Option<ActiveListeningSession>>,
    ab_loop: Mutex<playback_ab_loop::AbLoopController>,
    bookmarks: playback_bookmarks::BookmarksService,
    dsp_assets: Mutex<tae::DspAssetLibrary>,
    last_scene_ctx_sig: Mutex<String>,
    stream_title: Mutex<Option<(String, String)>>,
}

#[derive(Debug, Clone)]
struct ActiveListeningSession {
    bookmark_key: playback_bookmarks::ListeningKey,
    bookmark_live: bool,
    entry_id: String,
    track_id: String,
    stat_key: String,
    title: String,
    artist: String,
    cover: Option<String>,
    cover_source: Option<String>,
    source: String,
    snapshot_json: Option<String>,
    duration_sec: f64,
    last_position_sec: f64,
    accumulated_seconds: f64,
    total_played_seconds: f64,
    last_playing_at_ms: Option<i64>,
    ever_played: bool,
    play_counted: bool,
}

pub struct MovieSongLease(Arc<PlaybackCoordinator>);
impl Drop for MovieSongLease {
    fn drop(&mut self){
        let p=&self.0;let _serial=p.transport_serial.lock();let mut count=p.companion_mutes.lock();
        *count-=1;
        if *count==0 && let Some(native)=p.native()
            && let Err(e)=native.router.set_desired_volume(*p.volume.read() * *p.sleep_fade_gain.read()){
            tracing::warn!(error=%e,"could not restore local song output");
        }
    }
}

#[derive(Default)]
struct EngineEventInbox {
    rx: Option<crossbeam_channel::Receiver<tae::EngineEvent>>,
    pending: std::collections::VecDeque<tae::EngineEvent>,
}

impl EngineEventInbox {
    fn from_rx(rx: Option<crossbeam_channel::Receiver<tae::EngineEvent>>) -> Self {
        Self {
            rx,
            pending: std::collections::VecDeque::new(),
        }
    }

    fn clear(&mut self) {
        self.pending.clear();
        if let Some(rx) = self.rx.as_ref() {
            while rx.try_recv().is_ok() {}
        }
    }

    fn set_rx(&mut self, rx: crossbeam_channel::Receiver<tae::EngineEvent>) {
        self.pending.clear();
        self.rx = Some(rx);
    }

    fn pop_next(&mut self) -> Option<tae::EngineEvent> {
        if let Some(ev) = self.pending.pop_front() {
            return Some(ev);
        }
        self.rx.as_ref().and_then(|rx| rx.try_recv().ok())
    }

    fn drain_stale_crash_events(&mut self, min_gen: u64) {
        let mut kept = std::collections::VecDeque::new();
        while let Some(ev) = self.pop_next() {
            if matches!(ev.name.as_str(), "host-crashed" | "host-fatal")
                && !crash_event_generation(&ev.payload_json).is_some_and(|g| g < min_gen)
            {
                kept.push_back(ev);
            }
        }
        self.pending = kept;
    }

    fn drain_has_crash(&mut self, min_gen: u64) -> bool {
        let mut crashed = false;
        while let Some(ev) = self.pop_next() {
            if matches!(ev.name.as_str(), "host-crashed" | "host-fatal")
                && !crash_event_generation(&ev.payload_json).is_some_and(|g| g < min_gen)
            {
                crashed = true;
            }
        }
        crashed
    }
}

fn crash_event_generation(payload_json: &str) -> Option<u64> {
    serde_json::from_str::<serde_json::Value>(payload_json)
        .ok()
        .and_then(|v| v.get("generation").and_then(serde_json::Value::as_u64))
}

#[derive(Default)]
struct HotplugPollState {
    last_poll_at_ms: Option<i64>,
    last_diag_signature: String,
}

struct NativePlaybackObservation {
    generation: u64,
    entry_id: Option<String>,
    info: Arc<PlaybackInfo>,
}

struct NativeWindowCursor {
    items: Vec<TaeQueueItem>,
    base_items: NativeBaseItems,
    stream_kind: Option<NativeStreamKind>,
    revision: u64,
    track_serial: u64,
    queue_serial: u64,
    mode: String,
    failed: bool,
    terminal_boundary: bool,
    preferences_rev: (i64, i64, i64),
}

struct NativeStreamKind {
    window: Arc<QueuePlaybackWindow>,
    known_duration: bool,
    live: bool,
}

impl NativeStreamKind {
    fn is_live(cache: &mut Option<Self>, window: &Arc<QueuePlaybackWindow>, duration: f64) -> bool {
        // URL-only snapshots are live until the decoder reports a finite duration.
        let known_duration = duration.is_finite() && duration > 0.;
        if let Some(kind) = cache.as_ref()
            && Arc::ptr_eq(window, &kind.window) && kind.known_duration == known_duration
        {
            return kind.live;
        }
        let live = window.current.as_ref()
            .is_some_and(|e| playback_ab_loop::is_live_stream_entry(e, duration));
        *cache = Some(Self { window: Arc::clone(window), known_duration, live });
        live
    }
}

/// Keep at most the two hydrated items needed for the acknowledged window.
/// Provider bindings, measured loudness, and queue-end markers are applied separately.
#[derive(Default)]
struct NativeBaseItems {
    version: Option<ReadVersion>,
    slots: [Option<(QueueEntryView, TaeQueueItem)>; 2],
}

impl NativeBaseItems {
    fn refresh(&mut self, db: &TwilightDb) {
        let version = db.read_version().ok();
        if version != self.version {
            self.slots = [None, None];
            self.version = version;
        }
    }

    fn item(&mut self, slot: usize, db: &TwilightDb, entry: &QueueEntryView) -> TaeQueueItem {
        if let Some((cached_entry, item)) = &self.slots[slot]
            && cached_entry == entry
        {
            return item.clone();
        }
        let (ext, hydrated) = load_queue_ext(db, entry);
        let item = build_tae_queue_item_from_ext(entry, ext);
        self.slots[slot] = (hydrated && self.version.is_some())
            .then(|| (entry.clone(), item.clone()));
        item
    }
}

#[path="settings_restore_audio.rs"] mod settings_restore_audio;
#[path="playback_file_open.rs"]mod playback_file_open;
impl PlaybackCoordinator {
    fn restore_dsp(stack: &NativeAudioStack, settings: &AppSettings) -> CoreResult<()> {
        let pinned = settings
            .dsp_pinned_scene_id
            .as_deref()
            .and_then(|id| settings.dsp_scenes.iter().find(|v| v.id == id));
        stack.dsp.set_profile_for_initial_restore(settings.headphone_compensation.contribution());
        stack.dsp.set_scenes(settings.dsp_scenes.clone());
        stack.dsp.pin_scene(settings.dsp_pinned_scene_id.clone());
        stack.dsp.set_active_scene_id(pinned.map(|s| s.id.clone()));
        if let Some(graph) = pinned
            .map(|s| &s.graph)
            .or(settings.dsp_rack_graph.as_ref())
        {
            stack
                .dsp
                .apply_state(settings.audio_processing.clone(), settings.headphone_compensation.manual_graph_on_restore(&settings.audio_processing,graph.clone()), true)?;
        } else if settings.audio_processing != AudioProcessingSettings::default() {
            stack
                .dsp
                .apply_state(settings.audio_processing.clone(), stack.dsp.graph(), true)?;
        }
        Ok(())
    }
    /// Constructs a [`PlaybackCoordinator`], optionally wiring a live [`NativeAudioStack`].
    pub fn new(
        db: TwilightDb,
        native: Option<NativeAudioStack>,
        persistence: PlaybackWorkspacePersistence,
        settings: &AppSettings,
    ) -> CoreResult<Self> {
        let now = now_epoch_ms();
        let initial_volume=settings.software_volume.clamp(0.,settings.audio_device_profiles.volume_ceiling);
        let route_warning = native.as_ref().and_then(|stack| {
            let locale = crate::i18n::resolve_locale(
                settings.language,
                None,
                crate::i18n::AppLocale::ZhCn,
            );
            output_edit::restore_for(stack, settings, locale)
                .err()
                .map(|e| e.to_string())
        });
        let automix = playback_automix::Observer::new(&persistence.session_path, settings);
        let vst3_dir = persistence.session_path.with_file_name("dsp-vst3");
        let (last_gen, engine_events) = if let Some(stack) = &native {
            let _ = stack.vst3.bind_storage_dir(&vst3_dir);
            Self::restore_dsp(stack, settings)?;
            // TAE starts at unity. A restored slider and ceiling must already
            // apply to the *decoder* before a queue is allowed to start.
            stack.router.set_desired_volume(initial_volume)?;
            automix.bind_stack(stack, settings);
            (
                stack.engine.generation(),
                Some(stack.engine.subscribe_events()),
            )
        } else {
            (0, None)
        };
        let workspace_error = workspace_service::import_native_workspace_for(
            &db,
            &persistence,
            crate::i18n::resolve_locale(settings.language, None, crate::i18n::AppLocale::ZhCn),
        )
        .err()
        .map(|e| e.to_string());
        let bookmarks = playback_bookmarks::BookmarksService::new(db.clone());
        let dsp_assets = tae::DspAssetLibrary::load(persistence.session_path.with_file_name("dsp-assets"))
            .unwrap_or_else(|_| {
                tae::DspAssetLibrary::load(std::env::temp_dir().join("twilight-dsp-assets"))
                    .expect("fallback dsp asset library")
            });
        if let Some(stack) = &native {
            for (id, path) in dsp_assets.ir_map() {
                stack.dsp.register_ir_asset(id, path);
            }
        }
        Ok(Self {
            provider_slots:Arc::new(crate::hub::provider_audio::Slots::new(settings.ncm_playback_quality)),
            loudnorm: playing_loudnorm::Observer::new(persistence.session_path.with_file_name("loudness-analysis-cache.json")),
            bpm: playing_bpm::Observer::new(db.clone(),persistence.session_path.with_file_name("bpm-analysis-cache.json"),settings.auto_analyze_bpm),
            automix,
            hotplug: Mutex::new(HotplugPollState::default()),
            last_engine_generation: AtomicU64::new(last_gen),
            observed_native: Mutex::new(None),
            engine_events: Mutex::new(EngineEventInbox::from_rx(engine_events)),
            db,
            native: native.map(OnceLock::from).unwrap_or_default(),
            input_provider:RwLock::new(None),
            recovery:Mutex::new(AudioRecoveryState::default()),
            persistence,
            cast_route:Default::default(),
            podcast_progress: OnceLock::new(),
            maintainer: Mutex::new(None),
            shared_snapshot: Mutex::new(None),
            unconfirmed_radio_queue: Mutex::new(None),
            play_mode: RwLock::new(settings.play_mode),
            clock: Mutex::new(PlaybackSessionClock::new(now)),
            sleep_timer: Mutex::new(SleepTimerController::new()),
            workspace_error: Mutex::new(None),
            workspace_import_error: Mutex::new(workspace_error),
            pending_history: Mutex::new(Vec::new()),
            last_played_entry: Mutex::new(None),
            volume: RwLock::new(initial_volume),
            last_audible_volume: RwLock::new(if initial_volume > 0.0 { initial_volume } else { crate::DEFAULT_SOFTWARE_VOLUME }),
            settings_volume: RwLock::new(settings.software_volume),
            settings_store: OnceLock::new(),
            volume_save: Mutex::new(None),
            volume_ceiling: RwLock::new(settings.audio_device_profiles.volume_ceiling),
            sleep_fade_gain: RwLock::new(1.0),
            companion_mutes: Mutex::new(0),
            previous_action: RwLock::new(settings.previous_button_action),
            resume_mode: RwLock::new(settings.playback_resume_mode),
            native_window: Mutex::new(None),
            transport_serial: ReentrantMutex::new(()),
            tone:Default::default(),
            route_warning:Mutex::new(route_warning),
            last_device_by_backend:Mutex::new(Default::default()),
            listening_tracker: Mutex::new(None),
            ab_loop: Mutex::new(playback_ab_loop::AbLoopController::default()),
            bookmarks,
            dsp_assets: Mutex::new(dsp_assets),
            last_scene_ctx_sig: Mutex::new(String::new()),
            stream_title: Mutex::new(None),
        })
    }

    /// Attaches a recovered engine to the existing application and SQLite queue.
    pub fn attach_native_engine(
        &self,
        engine: Arc<Engine>,
        settings: &AppSettings,
    ) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        if self.native.get().is_none() {
            let stack = NativeAudioStack::from_engine(engine);
            let _ = stack
                .vst3
                .bind_storage_dir(self.persistence.session_path.with_file_name("dsp-vst3"));
            if let Some(provider)=self.input_provider.read().clone(){stack.engine.set_input_provider(Some(provider))?;}
            let locale = self.resolved_locale();
            *self.route_warning.lock() = output_edit::restore_for(&stack, settings, locale)
                .err()
                .map(|e| e.to_string());
            for (id, path) in self.dsp_assets.lock().ir_map() {
                stack.dsp.register_ir_asset(id, path);
            }
            Self::restore_dsp(&stack, settings)?;
            let volume=settings.software_volume.clamp(0.,settings.audio_device_profiles.volume_ceiling);
            stack.router.set_desired_volume(self.song_gain(volume, *self.sleep_fade_gain.read()))?;
            let _ = self.native.set(stack);
            if let Some(bound) = self.native.get() {
                self.last_engine_generation
                    .store(bound.engine.generation(), Ordering::Release);
                self.engine_events
                    .lock()
                    .set_rx(bound.engine.subscribe_events());
                self.automix.bind_stack(bound, settings);
            }
        }
        self.apply_settings(settings);
        let state = self.snapshot();
        if let Some(window) = state.window {
            // Desktop retry may attach the engine after plugins are ready. Restoring a paused
            // historical ticket must not spend an audio grant before the user's next Play.
            if state.clock.state==PlaybackTransportState::Paused && (matches!(window.queue.source_kind.as_str(),"legacy"|"electron-active")||window.current.as_ref().is_some_and(crate::hub::provider_audio::legacy_ticket)){
                self.provider_slots.bind(&window);
                *self.native_window.lock()=None;
            }else{self.sync_native_window(&window, state.play_mode, false, state.clock.position)?;}
        }
        Ok(())
    }

    pub(crate) fn attach_settings(&self, store: &Arc<crate::settings::SettingsStore>) {
        let _ = self.settings_store.set(Arc::downgrade(store));
        self.bpm.attach_settings(store);
        self.loudnorm.attach_settings(store);
        self.provider_slots.attach_settings(store);
    }

    /// Apply live preferences without resetting the active queue's order.
    pub fn apply_settings(&self, settings: &AppSettings) {
        let _transport = self.transport_serial.lock();
        *self.volume_ceiling.write() = settings.audio_device_profiles.volume_ceiling;
        self.bpm.enable(settings.auto_analyze_bpm);
        *self.previous_action.write() = settings.previous_button_action;
        *self.resume_mode.write() = settings.playback_resume_mode;
        self.provider_slots.set_legacy_quality(settings.ncm_playback_quality);
        // A setting unrelated to volume must not reset a live slider/remote edit to the
        // last saved gain. A changed persisted volume (profile/restore) still applies.
        let mut saved=self.settings_volume.write();
        let desired=if *saved!=settings.software_volume { self.volume_save.lock().take();settings.software_volume } else { *self.volume.read() };
        *saved=settings.software_volume;
        let clamped = desired.clamp(0.0, settings.audio_device_profiles.volume_ceiling);
        *self.volume.write() = clamped;
        if clamped > 0.0 { *self.last_audible_volume.write() = clamped; }
        if let Some(stack) = self.native.get() {
            let eff = self.song_gain(clamped,*self.sleep_fade_gain.read());
            let _ = stack.router.set_desired_volume(eff);
            if stack.dsp.sync_scenes(
                settings.dsp_scenes.clone(),
                settings.dsp_pinned_scene_id.clone(),
            ) {
                self.last_scene_ctx_sig.lock().clear();
            }
        }
        self.automix.apply_settings(settings, self.native.get());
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
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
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
        self.bind_new_list(&q_snap.id, play_mode, auto_play)
    }

    /// Stage the selected stream and route its native acknowledgment to its owner.
    /// A rejected station stays selected for retry; the podcast page restores its old window.
    pub(crate) fn play_stream_page_window(
        &self,
        items: &[QueueInsertItem],
        index: usize,
        position: f64,
        duration: f64,
        owner: StreamPage,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.ensure_audio_recovered()?;
        let locale = self.resolved_locale();
        let stack = self
            .native
            .get()
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable")
                        .into(),
                )
            })?;
        if index >= items.len() {
            return Err(CoreError::InvalidArgument(
                crate::i18n::pick(
                    locale,
                    "所选项目位置不存在",
                    "Selected item index does not exist",
                )
                .into(),
            ));
        }
        let previous = self.snapshot();
        // Electron restores normal speed when leaving a podcast, without changing the user's
        // unrelated DSP rate on ordinary station-to-station switches.
        let leaving_podcast = previous
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .is_some_and(|e| {
                e.snapshot_json
                    .as_deref()
                    .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                    .is_some_and(|s| s["source"] == "podcast")
            });
        let (kind, requested_rate) = match owner {
            StreamPage::Radio => ("radio", leaving_podcast.then_some(1.)),
            StreamPage::Podcast { rate } => ("podcast", Some(rate)),
        };
        // A directly selected collection leaves Heart mode, like CorePlaybackSession::stagePages.
        let mode = if previous.play_mode == PlaybackOrderMode::Heart {
            PlaybackOrderMode::Sequential
        } else {
            previous.play_mode
        };
        let queue = create_library_queue(
            &self.db,
            None,
            items,
            if mode == PlaybackOrderMode::Shuffle {
                QueueOrder::Shuffle
            } else {
                QueueOrder::Original
            },
            Some(to_queue_play_mode(mode)),
            Some(index),
            kind,
            None,
        )?;
        let staged = LibraryNativeQueueMaintainer::bind(&self.db, &queue.id)?;
        let window = staged.current_window().cloned().ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(locale, "播放队列为空", "Playback queue is empty").into(),
            )
        })?;
        let selected = window.current.as_ref().ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(locale, "所选项目不可用", "Selected item is unavailable").into(),
            )
        })?;
        if selected.track_id != items[index].track_id {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "所选项目与准备的队列不一致",
                    "Selected item does not match the prepared queue",
                )
                .into(),
            ));
        }
        let prev_info = stack.engine.playback_info()?;
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let accept = (|| -> CoreResult<f64> {
            self.sync_native_window_inner(&window, mode, true, position, false)?;
            match requested_rate {
                Some(rate) => Ok(stack.dsp.request_playback_rate(rate)?),
                None => Ok(stack.engine.playback_info()?.playback_rate),
            }
        })();
        let rate = match accept {
            Ok(rate) => rate,
            Err(err) if matches!(owner, StreamPage::Radio) => {
                // Source-owned radio adopts the attempted occurrence on native Load/Play
                // failure (CorePlaybackSession.load / failStopped). Do not resume the old
                // station: it no longer owns this decoder. Preflight errors above retain it.
                let now = now_epoch_ms();
                self.finish_listening_session(now, false);
                *self.unconfirmed_radio_queue.lock() = Some(queue.id.clone());
                *self.maintainer.lock() = Some(staged);
                *self.play_mode.write() = mode;
                *self.native_window.lock() = None;
                *self.stream_title.lock() = None;
                self.reset_ab_loop_for_entry(Some(selected), Some(0.));
                let stopped = stack
                    .engine
                    .stop()
                    .and_then(|_| stack.engine.playback_info());
                let confirmed = stopped
                    .as_ref()
                    .is_ok_and(|s| s.state == tae::PlaybackState::Stopped);
                self.clock.lock().begin(
                    PlaybackClockTransition {
                        track_id: selected.track_id.clone(),
                        position: 0.,
                        duration: Some(0.),
                        rate: Some(1.),
                        state: Some(if confirmed {
                            PlaybackTransportState::Idle
                        } else {
                            PlaybackTransportState::Stalled
                        }),
                    },
                    now,
                );
                if !confirmed {
                    return Err(CoreError::Conflict(match locale {
                        crate::i18n::AppLocale::ZhCn => {
                            format!("电台打开失败：{err}；未能确认音频已停止")
                        }
                        crate::i18n::AppLocale::EnUs => {
                            format!("Failed to open station: {err}; could not confirm audio stopped")
                        }
                    }));
                }
                return Err(err);
            }
            Err(err) => {
                // TAE_Play can stop the previous pipeline before rejecting the incoming
                // decoder. Restore its confirmed current + next, position, transport and rate.
                let restore = (|| -> CoreResult<()> {
                    if let Some(ref w) = previous.window
                        && w.current.is_some()
                    {
                        let playing = matches!(
                            previous.clock.state,
                            PlaybackTransportState::Playing | PlaybackTransportState::Loading
                        );
                        let pos = if prev_info.position.is_finite() {
                            prev_info.position.max(0.)
                        } else {
                            previous.clock.position
                        };
                        self.sync_native_window_inner(w, previous.play_mode, playing, pos, false)?;
                        self.clock
                            .lock()
                            .seek(pos, Some(previous.clock.state), now_epoch_ms());
                        if requested_rate.is_some() {
                            stack.dsp.request_playback_rate(prev_info.playback_rate)?;
                        }
                    } else {
                        stack.engine.stop()?;
                    }
                    Ok(())
                })();
                if let Err(rollback) = restore {
                    self.clock.lock().set_transport(
                        PlaybackTransportState::Paused,
                        None,
                        now_epoch_ms(),
                    );
                    return Err(CoreError::Conflict(match locale {
                        crate::i18n::AppLocale::ZhCn => {
                            format!("播放启动失败：{err}；原播放无法恢复：{rollback}")
                        }
                        crate::i18n::AppLocale::EnUs => {
                            format!("Failed to start playback: {err}; unable to restore previous playback: {rollback}")
                        }
                    }));
                }
                return Err(err);
            }
        };
        let now = now_epoch_ms();
        self.finish_listening_session(now, false);
        *self.maintainer.lock() = Some(staged);
        *self.play_mode.write() = mode;
        self.reset_ab_loop_for_entry(Some(selected), Some(duration));
        self.clock.lock().begin(
            PlaybackClockTransition {
                track_id: selected.track_id.clone(),
                position,
                duration: Some(duration),
                rate: Some(rate),
                state: Some(PlaybackTransportState::Playing),
            },
            now,
        );
        *self.last_played_entry.lock() = None;
        self.record_played_entry(selected, mode, now);
        self.start_listening_session(selected, now, true);
        if matches!(owner, StreamPage::Radio) {
            self.unconfirmed_radio_queue.lock().take();
            self.save_playback_session(*self.resume_mode.read())?;
        }
        Ok(self.state_with_window(Some(window)))
    }

    pub fn load_playlist(
        &self,
        view: &twilight_db::playlist_view::PlaylistSnapshot,
        start_index: usize,
        play_mode: PlaybackOrderMode,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        let order = if play_mode == PlaybackOrderMode::Shuffle {
            QueueOrder::Shuffle
        } else {
            QueueOrder::Original
        };
        let queue = twilight_db::queue::create_playlist_queue(
            &self.db,
            view,
            order,
            to_queue_play_mode(play_mode),
            start_index,
        )?;
        self.bind_new_list(&queue.id, play_mode, true)
    }

    pub fn play_search_item(
        &self,
        expected: &PlaybackCoordinatorState,
        library_revision: i64,
        versions: &twilight_db::music_search::VersionStamp,
        item: &QueueInsertItem,
        track: Option<&twilight_db::library::TrackRecord>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.apply_search_item(
            expected,
            library_revision,
            versions,
            item,
            track,
            cancel,
            false,
        )
    }

    pub fn enqueue_search_item(
        &self,
        expected: &PlaybackCoordinatorState,
        library_revision: i64,
        versions: &twilight_db::music_search::VersionStamp,
        item: &QueueInsertItem,
        track: Option<&twilight_db::library::TrackRecord>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.apply_search_item(
            expected,
            library_revision,
            versions,
            item,
            track,
            cancel,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_search_item(
        &self,
        expected: &PlaybackCoordinatorState,
        library_revision: i64,
        versions: &twilight_db::music_search::VersionStamp,
        item: &QueueInsertItem,
        track: Option<&twilight_db::library::TrackRecord>,
        cancel: &std::sync::atomic::AtomicBool,
        append: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        let current = self.check_search_transport(expected, cancel)?;
        if append && let Some(window) = current.window {
            twilight_db::music_search::append_to_queue(
                &self.db,
                &window.queue,
                library_revision,
                versions,
                item,
                track,
            )?;
            if let Some(maintainer) = self.maintainer.lock().as_mut() {
                maintainer.rebind_window(&self.db)?;
            }
            if window.current.is_none() {
                return self.jump_to_queue_index(0, None, true);
            }
            self.poll_native(now_epoch_ms())?;
            return Ok(self.snapshot());
        }
        let queue = twilight_db::music_search::create_playback_queue(
            &self.db,
            library_revision,
            versions,
            item,
            track,
        )?;
        self.bind_queue(&queue.id, PlaybackOrderMode::Sequential, true, 0.)
    }

    pub(crate) fn play_prepared_collection(
        &self,
        expected: &PlaybackCoordinatorState,
        cancel: &std::sync::atomic::AtomicBool,
        create: impl FnOnce(
            &twilight_db::TwilightDb,
        ) -> twilight_db::DbResult<twilight_db::queue::LibraryQueueSnapshot>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.play_prepared_list(expected,cancel,PlaybackOrderMode::Sequential,create)
    }
    pub(crate) fn play_prepared_list(&self,expected:&PlaybackCoordinatorState,cancel:&std::sync::atomic::AtomicBool,mode:PlaybackOrderMode,create:impl FnOnce(&twilight_db::TwilightDb)->twilight_db::DbResult<twilight_db::queue::LibraryQueueSnapshot>)->CoreResult<PlaybackCoordinatorState>{
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.check_search_transport(expected, cancel)?;
        let q = create(&self.db)?;
        self.bind_new_list(&q.id, mode, true)
    }

    pub(crate) fn play_local_search_query(
        &self,
        expected: &PlaybackCoordinatorState,
        page: &crate::SongSearchPage,
        items: &[QueueInsertItem],
        selected: usize,
        track: &twilight_db::library::TrackRecord,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.check_search_transport(expected, cancel)?;
        let queue = twilight_db::music_search::create_search_queue(
            &self.db,
            page.library_revision,
            &page.version_stamp,
            items,
            selected,
            Some(track),
            Some(cancel),
        )?;
        self.bind_queue(&queue.id, PlaybackOrderMode::Sequential, true, 0.)
    }

    /// Bind the actual order in the local detail, fencing both search identity and transport.
    pub fn play_collection_view(
        &self,
        expected: &PlaybackCoordinatorState,
        view: &mut crate::library_view::LibraryView,
        index: usize,
        mode: PlaybackOrderMode,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.resolved_locale();
        let track = view
            .rows(index..index.saturating_add(1))?
            .pop()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "当前详情没有所选歌曲",
                        "Selected track was not found in current details",
                    )
                    .into(),
                )
            })?
            .1;
        let (ids, _) = view.collection_queue().ok_or_else(|| {
            CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "当前详情不属于本地集合",
                "Current details do not belong to a local collection",
            ))
        })?;
        if ids.get(index) != Some(&track.id) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "集合中的所选歌曲已变化",
                    "Selected track in the collection has changed",
                )
                .into(),
            ));
        }
        self.play_displayed_library(expected,view,Some(index),mode,"search",cancel)
    }
    /// Bind the captured table order without hydrating all metadata or guessing a row by title.
    pub fn play_displayed_library(&self,expected:&PlaybackCoordinatorState,view:&crate::library_view::LibraryView,selected:Option<usize>,mode:PlaybackOrderMode,source:&str,cancel:&std::sync::atomic::AtomicBool)->CoreResult<PlaybackCoordinatorState>{
        let _transport=self.transport_serial.lock();
        self.stop_output_test();
        self.check_search_transport(expected,cancel)?;
        let order=if mode==PlaybackOrderMode::Shuffle{QueueOrder::Shuffle}else{QueueOrder::Original};
        let queue=twilight_db::queue::create_fenced_view_queue(&self.db,view.query_window(),&view.query_fence(),selected,order,to_queue_play_mode(mode),source,cancel)?;
        self.bind_new_list(&queue.id, mode, true)
    }
    fn check_search_transport(
        &self,
        expected: &PlaybackCoordinatorState,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.poll_native(now_epoch_ms())?;
        let current = self.snapshot();
        let selection = |s: &PlaybackCoordinatorState| {
            s.window.as_ref().map(|w| {
                (
                    w.queue.id.clone(),
                    w.queue.revision,
                    w.queue.selected_entry_id.clone(),
                )
            })
        };
        let locale = self.resolved_locale();
        if cancel.load(std::sync::atomic::Ordering::Acquire)
            || selection(&current) != selection(expected)
            || current.clock.epoch != expected.clock.epoch
            || current.clock.state != expected.clock.state
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "播放状态已变化，已取消搜索播放请求",
                    "Playback state changed; search playback request cancelled",
                )
                .into(),
            ));
        }
        if self.native.get().is_none() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable")
                    .into(),
            ));
        }
        Ok(current)
    }

    // Shuffle All creates an already shuffled queue instead of calling set_play_mode.
    // Binding an existing session or starting a source with a fixed order isn't a mode choice.
    fn bind_new_list(
        &self,
        queue_id: &str,
        mode: PlaybackOrderMode,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let shuffle_all = mode == PlaybackOrderMode::Shuffle && *self.play_mode.read() != mode;
        let state = self.bind_queue(queue_id, mode, auto_play, 0.)?;
        if shuffle_all {
            self.remember_play_mode(mode)?;
        }
        Ok(state)
    }

    /// Binds an existing SQLite queue ID and synchronizes the 2-slot active+next window.
    pub fn bind_queue(
        &self,
        queue_id: &str,
        play_mode: PlaybackOrderMode,
        auto_play: bool,
        start_position_sec: f64,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if auto_play {self.ensure_audio_recovered()?;}
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let now = now_epoch_ms();
        self.finish_listening_session(now, false);
        let maint = LibraryNativeQueueMaintainer::bind(&self.db, queue_id)?;
        let win = maint.current_window().cloned();
        *self.maintainer.lock() = Some(maint);
        *self.play_mode.write() = play_mode;
        *self.stream_title.lock() = None;

        if let Some(ref w) = win
            && let Some(ref cur) = w.current
        {
            let dur = entry_duration_seconds(cur);
            self.reset_ab_loop_for_entry(Some(cur), Some(dur));
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: cur.track_id.clone(),
                    position: start_position_sec,
                    duration: Some(dur),
                    rate: Some(1.0),
                    state: Some(PlaybackTransportState::Paused),
                },
                now,
            );
            self.sync_native_window(w, play_mode, auto_play, start_position_sec)?;
            if auto_play {
                let play_now = now_epoch_ms();
                self.clock
                    .lock()
                    .set_transport(PlaybackTransportState::Playing, None, play_now);
                self.start_listening_session(cur, play_now, true);
            }
        } else {
            self.reset_ab_loop_for_entry(None, None);
            self.clock.lock().reset(now);
            if let Some(stack) = self.native.get() {
                let _ = stack.engine.stop();
            }
        }

        Ok(self.state_with_window(win))
    }

    /// Starts or resumes playback on the bound active track.
    pub fn play(&self) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::Play)?{return Ok(s)}
        self.ensure_audio_recovered()?;
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let now = now_epoch_ms();
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        if let Some(ref w) = win
            && let Some(ref cur) = w.current
        {
            let clock = self.clock.lock().snapshot().clone();
            let pos = if matches!(
                clock.state,
                PlaybackTransportState::Ended | PlaybackTransportState::Idle
            ) {
                0.0
            } else {
                clock.position
            };
            let sync_result = if let Some(stack) = self.native.get() {
                if self.native_window.lock().is_none()
                    || stack.engine.generation()
                        != self.last_engine_generation.load(Ordering::Acquire)
                {
                    self.sync_native_window(w, *self.play_mode.read(), true, pos)
                } else {
                    let src = self.native_record_item(cur).source;
                    let res = stack.engine.play(&src, pos).map_err(Into::into);
                    if res.is_ok() {
                        self.reapply_active_ab_loop(stack);
                    }
                    res
                }
            } else {
                Ok(())
            };
            if let Err(err) = sync_result {
                if matches!(
                    self.clock.lock().snapshot().state,
                    PlaybackTransportState::Playing | PlaybackTransportState::Loading
                ) {
                    let err_now = now_epoch_ms();
                    self.pause_listening_session(err_now);
                    self.clock
                        .lock()
                        .set_transport(PlaybackTransportState::Paused, None, err_now);
                }
                return Err(self.provider_slots.legacy_failure(cur).unwrap_or(err));
            }
            if matches!(
                clock.state,
                PlaybackTransportState::Ended | PlaybackTransportState::Idle
            ) {
                self.clock.lock().begin(
                    PlaybackClockTransition {
                        track_id: cur.track_id.clone(),
                        position: pos,
                        duration: Some(entry_duration_seconds(cur)),
                        rate: Some(clock.rate),
                        state: Some(PlaybackTransportState::Playing),
                    },
                    now,
                );
                if let Some(cursor) = self.native_window.lock().as_mut() {
                    cursor.terminal_boundary = false;
                }
            } else {
                self.clock
                    .lock()
                    .set_transport(PlaybackTransportState::Playing, None, now);
            }
            if self.unconfirmed_radio_queue.lock().as_deref()==Some(w.queue.id.as_str()) {
                self.unconfirmed_radio_queue.lock().take();
                self.save_playback_session(*self.resume_mode.read())?;
            }
            self.record_played_entry(cur, *self.play_mode.read(), now);
            self.resume_listening_session(cur, now);
        }
        Ok(self.state_with_window(win))
    }

    /// Pauses active playback keeping the current playhead anchored.
    pub fn pause(&self) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::Pause)?{return Ok(s)}
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let now = now_epoch_ms();
        if let Some(stack) = self.native.get() {
            stack.engine.pause()?;
        }
        self.clock
            .lock()
            .set_transport(PlaybackTransportState::Paused, None, now);
        self.pause_listening_session(now);
        Ok(self.snapshot())
    }

    /// Cast keeps the selected occurrence's timeline while silencing native output.
    pub(crate) fn stop_local_for_cast(&self,occurrence:&str)->CoreResult<f64>{
        let locale = self.resolved_locale();
        let _transport=self.transport_serial.lock();
        let now=now_epoch_ms();self.poll_native(now)?;
        if self.snapshot().window.and_then(|w|w.current).is_none_or(|e|e.entry_id!=occurrence){
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "投送前播放项目已变化",
                    "Playback item changed before casting",
                )
                .into(),
            ));
        }
        let pos=self.clock.lock().position_at(now);
        self.stop_output_test();self.pause_listening_session(now);self.reset_ab_loop_for_entry(None,None);
        self.automix.invalidate(self.native.get(),"cast");
        if let Some(s)=self.native.get(){
            s.engine.stop()?;
            if s.engine.playback_info()?.state!=tae::types::PlaybackState::Stopped{
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "本机播放引擎尚未确认停止",
                        "Local playback engine has not confirmed stop yet",
                    )
                    .into(),
                ));
            }
        }
        self.clock.lock().set_transport(PlaybackTransportState::Paused,None,now);Ok(pos)
    }

    /// Stops playback and resets the clock to `0.0s` `Idle`.
    pub fn stop(&self) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::End)?{return Ok(s)}
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        let now = now_epoch_ms();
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
        if !self
            .sleep_timer
            .lock()
            .state()
            .is_some_and(|s| s.desktop_stop && s.active)
        {
            self.sleep_timer.lock().cancel();
        }
        self.apply_sleep_fade_gain(1.0)?;
        Ok(self.snapshot())
    }

    fn demote_active_transport_to_paused(&self) {
        if matches!(
            self.clock.lock().snapshot().state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        ) {
            let err_now = now_epoch_ms();
            self.pause_listening_session(err_now);
            self.clock
                .lock()
                .set_transport(PlaybackTransportState::Paused, None, err_now);
        }
    }

    /// Seeks to `position_sec` within the current track.
    pub fn seek(&self, position_sec: f64) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::Seek(position_sec))?{return Ok(s)}
        self.seek_internal(position_sec, false)
    }

    /// A displayed lyric/timeline may outlive its queue occurrence.
    pub fn seek_occurrence(&self,entry_id:&str,position_sec:f64)->CoreResult<PlaybackCoordinatorState> {
        self.seek_occurrence_if_current(entry_id, position_sec)?.ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "播放项目已变化",
                    "Playback item has changed",
                )
                .into(),
            )
        })
    }

    /// Seek from a desktop gesture. If playback advanced while the gesture was queued,
    /// skip it rather than applying it to the next occurrence of the same track.
    pub fn seek_occurrence_if_current(
        &self,
        entry_id: &str,
        position_sec: f64,
    ) -> CoreResult<Option<PlaybackCoordinatorState>> {
        let transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
        let matches = self.maintainer.lock().as_ref()
            .and_then(|maintainer| maintainer.current_window())
            .and_then(|window| window.current.as_ref())
            .is_some_and(|entry| entry.entry_id == entry_id);
        if !matches {
            return Ok(None);
        }
        if self.is_managed_cast() {
            drop(transport);
            return self.seek_on_receiver(entry_id, position_sec).map(Some);
        }
        self.seek_internal(position_sec, false).map(Some)
    }

    fn seek_internal(
        &self,
        position_sec: f64,
        auto_play_restart: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let target_pos = position_sec.max(0.0);
        self.automix.invalidate(self.native.get(), "seek");
        let clock_state = self.clock.lock().snapshot().state;
        let is_active_transport = matches!(
            clock_state,
            PlaybackTransportState::Playing | PlaybackTransportState::Loading
        );
        let should_play = is_active_transport || auto_play_restart;
        let mut next_state = None;
        let mut started_from_inactive = false;
        let mut synced_window = false;

        if let Some(stack) = self.native.get() {
            let needs_window_resync = self.native_window.lock().is_none()
                || stack.engine.generation()
                    != self.last_engine_generation.load(Ordering::Acquire);
            if needs_window_resync {
                if should_play {
                    let win = self
                        .maintainer
                        .lock()
                        .as_ref()
                        .and_then(|m| m.current_window().cloned());
                    if let Some(ref w) = win
                        && w.current.is_some()
                    {
                        if let Err(err) =
                            self.sync_native_window(w, *self.play_mode.read(), true, target_pos)
                        {
                            self.demote_active_transport_to_paused();
                            return Err(err);
                        }
                        synced_window = true;
                        next_state = Some(PlaybackTransportState::Playing);
                        started_from_inactive = !is_active_transport;
                    } else if is_active_transport {
                        self.demote_active_transport_to_paused();
                    }
                }
            } else if auto_play_restart && !is_active_transport {
                let win = self
                    .maintainer
                    .lock()
                    .as_ref()
                    .and_then(|m| m.current_window().cloned());
                if let Some(ref w) = win
                    && let Some(ref cur) = w.current
                {
                    let src = self.native_record_item(cur).source;
                    if let Err(err) = stack.engine.play(&src, target_pos) {
                        self.demote_active_transport_to_paused();
                        return Err(err.into());
                    }
                    self.reapply_active_ab_loop(stack);
                    if let Some(cursor) = self.native_window.lock().as_mut() {
                        cursor.terminal_boundary = false;
                    }
                    next_state = Some(PlaybackTransportState::Playing);
                    started_from_inactive = true;
                }
            } else if let Err(err) = stack.engine.seek(target_pos) {
                self.demote_active_transport_to_paused();
                return Err(err.into());
            } else {
                self.reapply_active_ab_loop(stack);
            }
        } else if auto_play_restart && !is_active_transport {
            next_state = Some(PlaybackTransportState::Playing);
            started_from_inactive = true;
        }

        let now = now_epoch_ms();
        self.clock.lock().seek(target_pos, next_state, now);
        if started_from_inactive
            && let Some(cur) = self
                .maintainer
                .lock()
                .as_ref()
                .and_then(|m| m.current_window())
                .and_then(|w| w.current.clone())
        {
            if !synced_window {
                self.record_played_entry(&cur, *self.play_mode.read(), now);
            }
            self.resume_listening_session(&cur, now);
        }
        if let Some(session) = self.listening_tracker.lock().as_mut() {
            session.last_position_sec = target_pos;
        }
        Ok(self.snapshot())
    }

    /// Jumps to the next entry in the SQLite queue and rebinds the 2-slot native window.
    pub fn next(&self, auto_play: bool) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::Next(auto_play))?{return Ok(s)}
        if auto_play {self.ensure_audio_recovered()?;}
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        self.step_queue(1, auto_play)
    }

    /// Jumps to the previous entry OR restarts the current track if elapsed > `3.0s` and
    /// `PreviousButtonAction::Restart` is active.
    pub fn previous(&self, auto_play: bool) -> CoreResult<PlaybackCoordinatorState> {
        if let Some(s)=self.cast_command(crate::hub::cast_transport::Command::Previous(auto_play))?{return Ok(s)}
        if auto_play {self.ensure_audio_recovered()?;}
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        self.interrupt_desktop_stop()?;
        let now = now_epoch_ms();
        let cur_pos = self.clock.lock().position_at(now);
        if *self.previous_action.read() == PreviousButtonAction::Restart
            && cur_pos > PREVIOUS_RESTART_THRESHOLD_SECONDS
        {
            return self.seek_internal(0.0, auto_play);
        }
        self.step_queue(-1, auto_play)
    }

    /// Handles natural EOF transition via `LibraryNativeQueueMaintainer` and sleep timer boundary.
    pub fn on_track_ended(&self) -> CoreResult<(PlaybackCoordinatorState, bool)> {
        self.ensure_audio_recovered()?;
        let _transport = self.transport_serial.lock();
        let now = now_epoch_ms();
        self.finish_listening_session(now, true);
        let mode = *self.play_mode.read();
        let wrap = matches!(
            mode,
            PlaybackOrderMode::ListLoop | PlaybackOrderMode::Shuffle
        );
        let (win, reached_end) = {
            let mut guard = self.maintainer.lock();
            let Some(maint) = guard.as_mut() else {
                return Ok((self.state_with_window(None), true));
            };
            let cur_win = maint.rebind_window(&self.db)?.clone();
            if self.is_automatic_queue(&cur_win.queue.id) {
                if mode == PlaybackOrderMode::Repeat {
                    let cur_ok = cur_win
                        .current
                        .as_ref()
                        .is_some_and(|c| self.is_entry_automatically_eligible(c).unwrap_or(true));
                    if cur_ok {
                        maint.on_track_ended(&self.db)?
                    } else if let Some(next_entry) =
                        self.find_eligible_automatic_entry(&cur_win.queue, 1, wrap, 100)?
                    {
                        let _ = edit_library_queue(
                            &self.db,
                            maint.queue_id(),
                            cur_win.queue.revision,
                            LibraryQueueEdit::Select {
                                entry_id: next_entry.entry_id,
                            },
                        )?;
                        (maint.rebind_window(&self.db)?.clone(), false)
                    } else {
                        (cur_win, true)
                    }
                } else if let Some(next_entry) =
                    self.find_eligible_automatic_entry(&cur_win.queue, 1, wrap, 100)?
                {
                    let _ = edit_library_queue(
                        &self.db,
                        maint.queue_id(),
                        cur_win.queue.revision,
                        LibraryQueueEdit::Select {
                            entry_id: next_entry.entry_id,
                        },
                    )?;
                    (maint.rebind_window(&self.db)?.clone(), false)
                } else {
                    (cur_win, true)
                }
            } else {
                maint.on_track_ended(&self.db)?
            }
        };

        let timer_act = self.sleep_timer.lock().on_boundary(reached_end, now);
        match timer_act {
            SleepTimerAction::StopNow => {
                self.finish_desktop_stop(now)?;
                return Ok((self.state_with_window(Some(win)), true));
            }
            SleepTimerAction::PauseNow => {
                if !reached_end && let Some(ref cur) = win.current {
                    let dur = entry_duration_seconds(cur);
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
                    if let Some(stack) = self.native.get() {
                        let _ = stack.engine.pause();
                    }
                    return Ok((self.state_with_window(Some(win)), true));
                }
                let st = self.pause()?;
                return Ok((st, true));
            }
            SleepTimerAction::FadeGain(g) => {
                self.apply_sleep_fade_gain(g)?;
            }
            _ => {}
        }

        if reached_end {
            self.reset_ab_loop_for_entry(None, None);
            self.clock
                .lock()
                .set_transport(PlaybackTransportState::Ended, None, now);
            return Ok((self.state_with_window(Some(win)), true));
        }

        if let Some(ref cur) = win.current {
            let dur = entry_duration_seconds(cur);
            self.reset_ab_loop_for_entry(Some(cur), Some(dur));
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
            self.sync_native_window(&win, mode, true, 0.0)?;
            let play_now = now_epoch_ms();
            self.clock
                .lock()
                .set_transport(PlaybackTransportState::Playing, None, play_now);
            self.start_listening_session(cur, play_now, true);
        }
        Ok((self.state_with_window(Some(win)), false))
    }

    /// Switches playback order mode (`sequential`, `listLoop`, `repeat`, `shuffle`, `heart`).
    pub fn set_play_mode(&self, mode: PlaybackOrderMode) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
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
                Some(next_win)
            } else {
                None
            }
        };
        *self.play_mode.write() = mode;
        self.poll_native(now_epoch_ms())?;
        self.remember_play_mode(mode)?;
        Ok(self.state_with_window(win))
    }

    fn remember_play_mode(&self, mode: PlaybackOrderMode) -> CoreResult<()> {
        if let Some(store) = self.settings_store.get().and_then(std::sync::Weak::upgrade)
            && store.shared_snapshot().play_mode != mode
        {
            store.update(|s| s.play_mode = mode)?;
        }
        Ok(())
    }

    /// Sets user master volume clamped `[0.0, volume_ceiling]`.
    pub fn set_volume(&self, volume: f64) -> CoreResult<f64> {
        let _transport = self.transport_serial.lock();
        self.interrupt_desktop_stop()?;
        let ceiling = *self.volume_ceiling.read();
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, ceiling)
        } else {
            0.0
        };
        if let Some(stack) = self.native.get() {
            let eff = self.song_gain(clamped,*self.sleep_fade_gain.read());
            stack.router.set_desired_volume(eff)?;
        }
        *self.volume.write()=clamped;
        if clamped > 0.0 { *self.last_audible_volume.write() = clamped; }
        self.remember_volume(clamped);
        Ok(clamped)
    }

    /// Toggle between silence and the last confirmed audible gain (including slider and remote edits).
    pub fn toggle_user_mute(&self) -> CoreResult<f64> {
        let _transport = self.transport_serial.lock();
        let target = if *self.volume.read() > 0.0 { 0.0 } else { self.last_audible_volume.read().max(0.01) };
        self.set_volume(target)
    }

    fn song_gain(&self, volume:f64,fade:f64)->f64{if *self.companion_mutes.lock()>0{0.}else{volume*fade}}
    /// Acquire silence for the local song output only; queue, clock, mute preference and
    /// volume remain live. The final lease restores the user's *current* volume and fade.
    pub fn suppress_song_for_movie(self:&Arc<Self>)->CoreResult<MovieSongLease>{
        let locale = self.resolved_locale();
        let _serial=self.transport_serial.lock();
        let native=self.native().ok_or_else(||CoreError::NotFound(
            crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable").into(),
        ))?;
        if native.router.committed_config().exclusive{
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "独占音频模式下不支持 MV 原声",
                    "Original MV audio is not supported in exclusive audio mode",
                )
                .into(),
            ));
        }
        let mut count=self.companion_mutes.lock();
        if *count==0{native.router.set_desired_volume(0.)?;}
        *count+=1;
        Ok(MovieSongLease(self.clone()))
    }
    /// Cycle the same presets as PlayerBar.vue, from the engine's acknowledged rate.
    pub fn cycle_playback_rate(&self) -> CoreResult<f64> {
        let _transport = self.transport_serial.lock();
        let stack = self
            .native
            .get()
            .ok_or_else(|| CoreError::NotFound(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "音频引擎不可用",
                    "Audio engine is unavailable",
                )
                .into(),
            ))?;
        let presets = [0.75, 1., 1.25, 1.5, 2.];
        let rate = stack.engine.playback_info()?.playback_rate;
        let index = presets
            .iter()
            .position(|v| (v - rate).abs() < 0.001)
            .map_or(0, |i| (i + 1) % presets.len());
        let rate = stack.dsp.request_playback_rate(presets[index])?;
        self.poll_native(now_epoch_ms())?;
        Ok(rate)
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
        let previous_gain = *self.sleep_fade_gain.read();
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

    fn persist_fired_timer(&self) -> CoreResult<()> {
        if self.sleep_timer.lock().flush_fired_timer {
            self.save_playback_session(*self.resume_mode.read())?;
            self.sleep_timer.lock().flush_fired_timer = false;
        }
        Ok(())
    }

    fn finish_desktop_stop(&self, now: i64) -> CoreResult<()> {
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

    fn interrupt_desktop_stop(&self) -> CoreResult<()> {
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

    /// Discard headless PCM after decoding; remote receivers retain their own consumption cadence.
    pub(crate) fn consume_headless_pcm(&self, frames: usize) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        let Some(native) = self.native.get() else { return Ok(()); };
        if self.is_managed_cast() || native.router.committed_config().output.as_str() != "bridge-pcm" {
            return Ok(());
        }
        let mut remaining = frames.min(24_000);
        while remaining > 0 {
            let count = remaining.min(2048);
            let _ = native.engine.pull_bridge_pcm_timeline(count, 2, 65_536)?;
            remaining -= count;
        }
        Ok(())
    }

    /// Advances sleep timer & presentation clock on periodic UI/host tick (`~250ms–1s`).
    pub fn tick(&self, now_ms: i64) -> CoreResult<PlaybackCoordinatorState> {
        self.tick_with(now_ms, Self::snapshot)
    }

    /// Advances the same transport and observers as [`Self::tick`] without copying
    /// the hydrated queue on every desktop heartbeat.
    pub fn tick_shared(&self, now_ms: i64) -> CoreResult<Arc<PlaybackCoordinatorState>> {
        self.tick_with(now_ms, Self::shared_snapshot)
    }

    fn tick_with<T: From<PlaybackCoordinatorState>>(
        &self,
        now_ms: i64,
        snapshot: impl FnOnce(&Self) -> T,
    ) -> CoreResult<T> {
        self.flush_volume_preference(false)?;
        let _transport = self.transport_serial.lock();
        self.poll_native(now_ms)?;
        let (is_playing, soft_loop_seek) = {
            let mut clk = self.clock.lock();
            let _ = clk.estimate(now_ms);
            let snap = clk.snapshot();
            let playing = matches!(
                snap.state,
                PlaybackTransportState::Playing | PlaybackTransportState::Loading
            );
            let soft = if playing {
                let ab = self.ab_loop.lock();
                let st = ab.current();
                if st.mode == AbLoopMode::Soft {
                    st.a.zip(st.b)
                        .filter(|&(_, b)| clk.position_at(now_ms) + 0.02 >= b)
                        .map(|(a, _)| a)
                } else {
                    None
                }
            } else {
                None
            };
            (playing, soft)
        };
        if let Some(target_a) = soft_loop_seek {
            if self.is_managed_cast(){if let Some(rt)=self.cast_route.owner.get().and_then(std::sync::Weak::upgrade){rt.submit_managed_cast(crate::hub::CastTransportCommand::Seek(target_a),|_|{});}}
            else{let _ = self.seek_internal(target_a, false);}
        }
        self.flush_listening_progress(now_ms);
        let mut timer = self.sleep_timer.lock();
        let audible = is_playing
            && (!timer.state().is_some_and(|s| s.desktop_stop) || *self.volume.read() > 0.);
        let act = timer.tick(now_ms, audible);
        drop(timer);
        match act {
            SleepTimerAction::StopNow => self.finish_desktop_stop(now_ms)?,
            SleepTimerAction::FadeGain(ratio) => {
                if let Err(e) = self.apply_sleep_fade_gain(ratio) {
                    if self
                        .sleep_timer
                        .lock()
                        .state()
                        .is_some_and(|s| s.desktop_stop)
                    {
                        self.finish_desktop_stop(now_ms)?;
                    }
                    return Err(e);
                }
            }
            SleepTimerAction::PauseNow => {
                self.apply_sleep_fade_gain(1.0)?;
                return self.pause().map(T::from);
            }
            SleepTimerAction::ArmWaitTrackEnd => {
                if let Some(stack) = self.native.get() {
                    let _ = stack.engine.set_pause_at_track_end(true);
                }
            }
            SleepTimerAction::None => {}
        }
        self.persist_fired_timer()?;
        Ok(snapshot(self))
    }

    /// Saves current playback state & SQLite queue reference according to `PlaybackResumeMode`.
    pub fn save_playback_session(&self, mode: PlaybackResumeMode) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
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
        if self.unconfirmed_radio_queue.lock().as_deref()==Some(w.queue.id.as_str()) {return Ok(());}
        let cur = w.current.as_ref();
        let pos = match mode {
            PlaybackResumeMode::TrackAndPosition if cur.is_some() => {
                self.clock.lock().position_at(now_epoch_ms())
            }
            _ => 0.0,
        };
        let doc = PlaybackSessionDocument {
            version: 1,
            saved_at: now_epoch_ms().to_string(),
            mode,
            play_mode: *self.play_mode.read(),
            track_id: cur.map(|entry| entry.track_id.clone()).unwrap_or_default(),
            position: pos,
            library_queue: cur.map(|cur| LibraryPlaybackQueueReference {
                id: w.queue.id.clone(),
                revision: w.queue.revision,
                entry_id: cur.entry_id.clone(),
                index: cur.position,
            }),
            unselected_queue_id: cur.is_none().then_some(w.queue.id),
            sleep_timer: self
                .sleep_timer
                .lock()
                .state()
                .filter(|s| s.active && !s.triggered)
                .cloned(),
        };
        self.persistence.save_session(&doc)
    }

    /// Restores saved session (`track` or `trackAndPosition`) paused at target position.
    pub fn restore_playback_session(
        &self,
        mode: PlaybackResumeMode,
    ) -> CoreResult<Option<PlaybackCoordinatorState>> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        if mode == PlaybackResumeMode::Off {
            return Ok(None);
        }
        let Some(doc) = self.persistence.load_session()? else {
            return Ok(None);
        };
        if let Some(id) = doc.unselected_queue_id {
            self.bind_queue(&id, doc.play_mode, false, 0.)?;
        } else if let Some(qref) = doc.library_queue {
            let position = if mode == PlaybackResumeMode::TrackAndPosition {
                doc.position
            } else {
                0.
            };
            self.bind_queue(&qref.id, doc.play_mode, false, position)?;
        } else {
            return Ok(None);
        }
        let now = now_epoch_ms();
        if let Some(state) = doc.sleep_timer.filter(|s| {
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
        Ok(Some(self.snapshot()))
    }

    /// Routes a new audio output config via `tae::OutputRouter`.
    pub fn apply_output_config(&self, config: OutputConfig) -> CoreResult<OutputRouteOutcome> {
        let _guard=self.transport_serial.lock();
        self.stop_output_test();
        let Some(stack)=self.native() else{
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "音频引擎不可用",
                    "Audio engine is unavailable",
                )
                .into(),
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
        let Some(stack) = self.native.get() else {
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
        let Some(stack) = self.native.get() else {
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
        let Some(stack) = self.native.get() else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.audition.select(branch).map_err(Into::into)
    }

    /// Ends A/B audition (`keep_processed = true` commits candidate graph).
    pub fn end_dsp_audition(&self, keep_processed: bool) -> CoreResult<AuditionStatus> {
        let Some(stack) = self.native.get() else {
            return Err(CoreError::NotFound(
                "native audio stack not connected".to_string(),
            ));
        };
        stack.audition.end(keep_processed).map_err(Into::into)
    }

    /// Acquires a demand-counted spectrum/waveform visualization lease (`TAE_SetVisualizationDemand`).
    pub fn acquire_visualization_lease(&self) -> CoreResult<VisualizationLease> {
        let Some(stack) = self.native.get() else {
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
        let Some(stack) = self.native.get() else {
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
        let Some(stack) = self.native.get() else {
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
        let cur_item = self.native_record_item(cur);
        let nxt_item = self.native_record_item(nxt);
        let outcome =
            stack
                .automix
                .prepare_transition(mode, &cur_item, &nxt_item, allow_stem_enhancement)?;
        Ok(Some(outcome))
    }

    /// Reads current coordinator state snapshot.
    pub fn snapshot(&self) -> PlaybackCoordinatorState {
        let _transport = self.transport_serial.lock();
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        self.state_with_window(win)
    }

    /// Analysis received for the exact decoder source, including transient queue items.
    pub fn recording_bpm(&self,track_id:&str,path:&str)->Option<f64>{self.bpm.published(track_id,path)}
    pub fn bpm_cache_size(&self)->CoreResult<u64>{self.bpm.size()}
    pub fn clear_bpm_cache(&self)->CoreResult<()>{self.bpm.clear()}
    pub fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings_store
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }

    pub fn loudnorm_status(&self) -> &'static str {
        self.loudnorm.copy_for(self.resolved_locale())
    }
    pub fn loudnorm_waveform_peaks(&self, entry_id: &str) -> Option<String> {
        self.loudnorm.waveform_peaks_for_entry(entry_id)
    }
    pub fn loudness_cache_size(&self)->CoreResult<u64>{self.loudnorm.size()}
    pub fn clear_loudness_cache(&self)->CoreResult<()>{self.loudnorm.clear()}
    pub(crate) fn stop_bpm_observer(&self){self.bpm.shutdown()}
    pub(crate) fn stop_loudnorm_observer(&self){self.loudnorm.shutdown()}

    fn current_entry_with_duration(&self) -> (Option<QueueEntryView>, f64, bool) {
        let entry = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().and_then(|w| w.current.clone()));
        let clock_dur = self.clock.lock().snapshot().duration;
        match entry {
            Some(e) => {
                let dur = if clock_dur > 0.0 {
                    clock_dur
                } else {
                    entry_duration_seconds(&e)
                };
                let live = playback_ab_loop::is_live_stream_entry(&e, dur);
                (Some(e), dur, live)
            }
            None => (None, 0.0, false),
        }
    }

    fn reset_ab_loop_for_entry(&self, entry: Option<&QueueEntryView>, duration_hint: Option<f64>) {
        let (occ, available) = match entry {
            Some(e) => {
                let dur = duration_hint.unwrap_or_else(|| entry_duration_seconds(e));
                (
                    Some(e.entry_id.clone()),
                    !playback_ab_loop::is_live_stream_entry(e, dur),
                )
            }
            None => (None, false),
        };
        let had_loop = self.ab_loop.lock().reset_for_occurrence(occ, available);
        if had_loop && let Some(stack) = self.native.get() {
            let _ = stack.engine.set_loop_range(-1.0, -1.0);
        }
    }

    fn reapply_active_ab_loop(&self, stack: &NativeAudioStack) {
        let active_native = {
            let ab = self.ab_loop.lock();
            let st = ab.current();
            if st.mode == AbLoopMode::Native {
                st.a.zip(st.b)
            } else {
                None
            }
        };
        if let Some((a, b)) = active_native
            && stack.engine.set_loop_range(a, b).is_err()
        {
            self.ab_loop.lock().commit_active_mode(false);
        }
    }

    /// Returns the occurrence-scoped A–B loop state for the active track.
    pub fn ab_loop_state(&self) -> AbLoopState {
        let _transport = self.transport_serial.lock();
        let (entry, _dur, live) = self.current_entry_with_duration();
        let occ = entry.as_ref().map(|e| e.entry_id.as_str());
        self.ab_loop.lock().state_for(occ, entry.is_some() && !live)
    }

    /// Sets A–B loop start point (`A`), clearing `B` if `B <= A` or arming native/soft loop if `B > A`.
    pub fn set_ab_loop_a(
        &self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        position_sec: Option<f64>,
    ) -> CoreResult<AbLoopState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let occ = entry.as_ref().map(|e| e.entry_id.as_str());
        let pos = position_sec.unwrap_or_else(|| self.clock.lock().position_at(now_epoch_ms()));
        let locale = self.resolved_locale();
        let arm = self.ab_loop.lock().prepare_set_a_for(
            expected_revision,
            expected_occurrence_id,
            occ,
            entry.is_some() && !live,
            pos,
            dur,
            locale,
        )?;
        let native_confirmed = match arm {
            (Some(a), Some(b)) => self
                .native
                .get()
                .is_some_and(|s| s.engine.set_loop_range(a, b).is_ok()),
            _ => {
                if let Some(stack) = self.native.get() {
                    let _ = stack.engine.set_loop_range(-1.0, -1.0);
                }
                false
            }
        };
        Ok(self.ab_loop.lock().commit_active_mode(native_confirmed))
    }

    /// Sets A–B loop end point (`B`), rejecting `B <= A` cleanly without locking playback clock.
    pub fn set_ab_loop_b(
        &self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        position_sec: Option<f64>,
    ) -> CoreResult<AbLoopState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let occ = entry.as_ref().map(|e| e.entry_id.as_str());
        let pos = position_sec.unwrap_or_else(|| self.clock.lock().position_at(now_epoch_ms()));
        let locale = self.resolved_locale();
        let (a, b) = self.ab_loop.lock().prepare_set_b_for(
            expected_revision,
            expected_occurrence_id,
            occ,
            entry.is_some() && !live,
            pos,
            dur,
            locale,
        )?;
        let native_confirmed = self
            .native
            .get()
            .is_some_and(|s| s.engine.set_loop_range(a, b).is_ok());
        Ok(self.ab_loop.lock().commit_active_mode(native_confirmed))
    }

    /// Toggles A–B loop (`Off -> Set A -> Set B -> Clear`).
    pub fn toggle_ab_loop(
        &self,
        expected_revision: u64,
        expected_occurrence_id: &str,
        position_sec: Option<f64>,
    ) -> CoreResult<AbLoopState> {
        let current = self.ab_loop_state();
        if !current.available || current.b.is_some() {
            return self.clear_ab_loop(Some(expected_revision), Some(expected_occurrence_id));
        }
        if current.a.is_none() {
            self.set_ab_loop_a(expected_revision, expected_occurrence_id, position_sec)
        } else {
            self.set_ab_loop_b(expected_revision, expected_occurrence_id, position_sec)
        }
    }

    /// Clears active A–B loop interval and resets native loop range.
    pub fn clear_ab_loop(
        &self,
        expected_revision: Option<u64>,
        expected_occurrence_id: Option<&str>,
    ) -> CoreResult<AbLoopState> {
        let _transport = self.transport_serial.lock();
        let (entry, _dur, live) = self.current_entry_with_duration();
        let occ = entry.as_ref().map(|e| e.entry_id.as_str());
        let st = self.ab_loop.lock().clear_fenced_for(
            expected_revision,
            expected_occurrence_id,
            occ,
            entry.is_some() && !live,
            self.resolved_locale(),
        )?;
        if let Some(stack) = self.native.get() {
            let _ = stack.engine.set_loop_range(-1.0, -1.0);
        }
        Ok(st)
    }

    /// Cheap change detector for views; reading the catalog itself goes through SQLite.
    pub fn bookmarks_revision(&self) -> u64 { self.bookmarks.revision() }

    /// Observe edits from other controllers without reloading bookmarks or the queue.
    pub fn ab_loop_revision(&self) -> u64 { self.ab_loop.lock().current().revision }

    /// Runs a UI command against the displayed revision. Keep the check and the operation
    /// under the same transport lock, including when the same track occurs twice in the queue.
    pub fn apply_bookmark_command(
        &self, shown: &BookmarkSelection, cmd: BookmarkCommand,
    ) -> CoreResult<Option<PlaybackCoordinatorState>> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        if self.bookmarks_revision() != shown.revision {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "书签已变化，请核对当前列表后重试",
                    "Bookmarks changed; verify the current list and retry",
                )
                .into(),
            ));
        }
        // Rename and remove address a bookmark by id; neither depends on a playing track.
        if !matches!(cmd, BookmarkCommand::Rename(..) | BookmarkCommand::Remove(_)) {
            let (entry,_,_) = self.current_entry_with_duration();
            let current = entry.as_ref().map(|e| (e.track_id.as_str(),e.entry_id.as_str()));
            let target = shown.track_id.as_deref().zip(shown.occurrence_id.as_deref());
            if current.is_none() || current != target {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "播放条目已变化，请重新选择书签",
                        "Playback item changed; please select the bookmark again",
                    )
                    .into(),
                ));
            }
        }
        match cmd {
            BookmarkCommand::Add(label) => self.add_bookmark_at_current(label.as_deref(),shown.track_id.as_deref(),shown.occurrence_id.as_deref()).map(|_| None),
            BookmarkCommand::Seek(id) => self.jump_to_bookmark(&id,shown.track_id.as_deref(),shown.occurrence_id.as_deref()).map(Some),
            BookmarkCommand::AcceptResume => self.accept_resume_offer().map(Some),
            BookmarkCommand::DismissResume => self.dismiss_resume_offer().map(|_| None),
            BookmarkCommand::Rename(id,label) => self.rename_bookmark(&id,&label).map(|_| None),
            BookmarkCommand::Remove(id) => self.remove_bookmark(&id).map(|_| None),
        }
    }

    /// The library menu prefers a resume mark, then the first mark in position/creation order.
    pub fn preferred_library_bookmark(&self,track:&twilight_db::library::TrackRecord)->CoreResult<Option<PlaybackBookmark>>{
        let items=self.bookmarks.library_items(track,self.resolved_locale())?;
        Ok(items.iter().find(|b|b.kind==BookmarkKind::Resume).cloned().or_else(||items.into_iter().next()))
    }
    pub fn play_library_bookmark(&self,expected:&PlaybackCoordinatorState,view:&twilight_db::library::QueryWindowSnapshot,clicked:&twilight_db::library::TrackRecord,bookmark:&PlaybackBookmark)->CoreResult<PlaybackCoordinatorState>{
        let index=view.rowids.iter().position(|&id|id==clicked.rowid_seq).ok_or_else(||CoreError::NotFound("曲目已不在当前列表中".into()))?;
        self.play_displayed_bookmark(expected,view,&twilight_db::library::QueryFence::library(view.library_revision),index,clicked,bookmark,&std::sync::atomic::AtomicBool::new(false))
    }
    pub fn play_displayed_bookmark(&self,expected:&PlaybackCoordinatorState,view:&twilight_db::library::QueryWindowSnapshot,fence:&twilight_db::library::QueryFence,index:usize,clicked:&twilight_db::library::TrackRecord,bookmark:&PlaybackBookmark,cancel:&std::sync::atomic::AtomicBool)->CoreResult<PlaybackCoordinatorState>{
        let _transport=self.transport_serial.lock();
        if view.rowids.get(index)!=Some(&clicked.rowid_seq){return Err(CoreError::Conflict("当前曲目位置已变化".into()))}
        let marks=self.bookmarks.library_items(clicked,self.resolved_locale())?;
        let mark=marks.iter().find(|b|b.id==bookmark.id && b.track_key==bookmark.track_key).ok_or_else(||CoreError::Conflict("书签已变化，请重新打开菜单".into()))?;
        self.check_search_transport(expected,cancel)?;
        let mode=if expected.play_mode==PlaybackOrderMode::Heart{PlaybackOrderMode::Sequential}else{expected.play_mode};
        let order=if mode==PlaybackOrderMode::Shuffle{QueueOrder::Shuffle}else{QueueOrder::Original};
        let queue=twilight_db::queue::create_fenced_view_queue(&self.db,view,fence,Some(index),order,to_queue_play_mode(mode),"library",cancel)?;
        self.bind_queue(&queue.id,mode,true,mark.position_seconds)
    }
    /// Lists bookmarks and long-track resume offer for the active track.
    pub fn bookmarks_state(&self) -> CoreResult<BookmarksState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let pos = self.clock.lock().position_at(now_epoch_ms());
        self.bookmarks
            .list_for_entry_for(entry.as_ref(), dur, live, pos, self.resolved_locale())
    }

    /// Adds a manual bookmark at the current playhead for the active track.
    pub fn add_bookmark_at_current(
        &self,
        label: Option<&str>,
        expected_track_id: Option<&str>,
        expected_occurrence_id: Option<&str>,
    ) -> CoreResult<BookmarksState> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let Some(entry) = entry else {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "当前没有正在播放的歌曲",
                    "No track is currently playing",
                )
                .into(),
            ));
        };
        if let Some(tid) = expected_track_id
            && entry.track_id != tid
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "STALE_TRACK: 当前曲目已变化",
                    "STALE_TRACK: Current track has changed",
                )
                .into(),
            ));
        }
        if let Some(occ) = expected_occurrence_id
            && entry.entry_id != occ
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "STALE_OCCURRENCE: 播放条目已变化",
                    "STALE_OCCURRENCE: Playback item has changed",
                )
                .into(),
            ));
        }
        let now = now_epoch_ms();
        let pos = self.clock.lock().position_at(now);
        self.bookmarks
            .add_bookmark_for(&entry, pos, dur, live, label, BookmarkKind::Manual, now, locale)
    }

    /// Renames a stored bookmark by ID.
    pub fn rename_bookmark(&self, bookmark_id: &str, new_label: &str) -> CoreResult<BookmarksState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let now = now_epoch_ms();
        let pos = self.clock.lock().position_at(now);
        self.bookmarks.rename_bookmark_for(
            bookmark_id,
            new_label,
            entry.as_ref(),
            dur,
            live,
            pos,
            now,
            self.resolved_locale(),
        )
    }

    /// Removes a stored bookmark by ID.
    pub fn remove_bookmark(&self, bookmark_id: &str) -> CoreResult<BookmarksState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let pos = self.clock.lock().position_at(now_epoch_ms());
        self.bookmarks.remove_bookmark_for(
            bookmark_id,
            entry.as_ref(),
            dur,
            live,
            pos,
            self.resolved_locale(),
        )
    }

    /// Seeks the active occurrence to a saved bookmark's timestamp.
    pub fn jump_to_bookmark(
        &self,
        bookmark_id: &str,
        expected_track_id: Option<&str>,
        expected_occurrence_id: Option<&str>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        let (entry, _dur, live) = self.current_entry_with_duration();
        let Some(entry) = entry else {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "当前没有正在播放的歌曲",
                    "No track is currently playing",
                )
                .into(),
            ));
        };
        if live {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "直播流不支持书签跳转",
                    "Bookmark seeking is not supported for live streams",
                )
                .into(),
            ));
        }
        if let Some(tid) = expected_track_id
            && entry.track_id != tid
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "STALE_TRACK: 当前曲目已变化",
                    "STALE_TRACK: Current track has changed",
                )
                .into(),
            ));
        }
        if let Some(occ) = expected_occurrence_id
            && entry.entry_id != occ
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "STALE_OCCURRENCE: 播放条目已变化",
                    "STALE_OCCURRENCE: Playback item has changed",
                )
                .into(),
            ));
        }
        let pos = self.bookmarks.bookmark_position_for(bookmark_id, &entry, locale)?;
        let result = if self.is_managed_cast(){drop(_transport);self.seek_on_receiver(&entry.entry_id,pos)?}else{self.seek_internal(pos,false)?};
        self.bookmarks.dismiss_offer(Some(&entry.entry_id));
        Ok(result)
    }

    /// Dismisses the long-track resume offer for the active occurrence.
    pub fn dismiss_resume_offer(&self) -> CoreResult<BookmarksState> {
        let _transport = self.transport_serial.lock();
        let (entry, dur, live) = self.current_entry_with_duration();
        let occ = entry.as_ref().map(|e| e.entry_id.as_str());
        self.bookmarks.dismiss_offer(occ);
        let pos = self.clock.lock().position_at(now_epoch_ms());
        self.bookmarks
            .list_for_entry_for(entry.as_ref(), dur, live, pos, self.resolved_locale())
    }

    /// Jumps to the active occurrence's long-track resume bookmark and dismisses the offer.
    pub fn accept_resume_offer(&self) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        let state = self.bookmarks_state()?;
        let Some(offer) = state.resume_offer else {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "当前没有可恢复的续播点",
                    "No resume point is currently available",
                )
                .into(),
            ));
        };
        let result = if self.is_managed_cast(){drop(_transport);self.seek_on_receiver(&offer.occurrence_id,offer.position_seconds)?}else{self.seek_internal(offer.position_seconds,false)?};
        self.bookmarks.dismiss_offer(Some(&offer.occurrence_id));
        Ok(result)
    }

    /// Lists all managed DSP assets (IR, EQ correction, VST3 preset/state).
    pub fn dsp_assets_list(&self) -> Vec<tae::DspAssetRecord> {
        self.dsp_assets.lock().list().to_vec()
    }

    /// Adopt a legacy server inventory into the canonical managed asset owner.
    pub fn adopt_dsp_assets(&self, records: Vec<tae::DspAssetRecord>) -> CoreResult<()> {
        let mut assets = self.dsp_assets.lock();
        assets.adopt(records)?;
        if let Some(stack) = self.native.get() {
            for (id, path) in assets.ir_map() {
                stack.dsp.register_ir_asset(id, path);
            }
        }
        Ok(())
    }

    pub(crate) fn import_dsp_asset_bytes(&self,kind:tae::DspAssetKind,name:&str,bytes:&[u8])->CoreResult<tae::DspAssetRecord>{
        let rec=self.dsp_assets.lock().import_bytes(kind,name,name,bytes)?;
        if rec.kind==tae::DspAssetKind::ImpulseResponse && let Some(stack)=self.native.get(){stack.dsp.register_ir_asset(rec.id.clone(),rec.path.clone());}
        Ok(rec)
    }

    /// Imports a managed DSP asset file into content-addressed storage and registers IR paths.
    pub fn import_dsp_asset(
        &self,
        kind: tae::DspAssetKind,
        source_path: &Path,
        custom_name: Option<&str>,
    ) -> CoreResult<tae::DspAssetRecord> {
        let rec = self
            .dsp_assets
            .lock()
            .import_file(kind, source_path, custom_name)?;
        if rec.kind == tae::DspAssetKind::ImpulseResponse
            && let Some(stack) = self.native.get()
        {
            stack.dsp.register_ir_asset(rec.id.clone(), rec.path.clone());
        }
        Ok(rec)
    }

    /// Removes a managed DSP asset if unreferenced by `settings.dsp_scenes` or the active rack.
    pub fn remove_dsp_asset(&self, asset_id: &str, settings: &AppSettings) -> CoreResult<()> {
        let active_graph = self.native.get().map(|s| s.dsp.graph());
        self.dsp_assets
            .lock()
            .remove(asset_id, &settings.dsp_scenes, active_graph.as_ref())?;
        Ok(())
    }

    /// Exports scenes and referenced managed assets into a `.tedsp` Stored-ZIP archive.
    pub fn export_tedsp(&self, name: &str, settings: &AppSettings) -> CoreResult<Vec<u8>> {
        let assets = self.dsp_assets.lock();
        tae::export_tedsp_archive_bytes(
            name,
            &settings.dsp_scenes,
            settings.dsp_pinned_scene_id.clone(),
            assets.list(),
        )
        .map_err(Into::into)
    }

    /// Imports a `.tedsp` Stored-ZIP archive into the managed asset library and returns imported scenes.
    pub fn import_tedsp(&self, bytes: &[u8]) -> CoreResult<tae::TedspImportOutcome> {
        let mut assets = self.dsp_assets.lock();
        let outcome = tae::import_tedsp_archive(bytes, &mut assets)?;
        if let Some(stack) = self.native.get() {
            for (id, path) in assets.ir_map() {
                stack.dsp.register_ir_asset(id, path);
            }
        }
        Ok(outcome)
    }

    /// Scans all configured VST3 directories via `twilight-vst3-scanner.exe`.
    pub fn scan_vst3_plugins(&self) -> CoreResult<Vec<tae::Vst3PluginEntry>> {
        let locale = self.resolved_locale();
        let Some(stack) = self.native.get() else {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable")
                    .into(),
            ));
        };
        if !stack.vst3.is_enabled() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "VST3 插件支持已关闭，请先在资料库启用 VST3",
                "VST3 plugin support is disabled; enable VST3 in Library first",
            )));
        }
        let _ = stack.vst3.scan_all_discovered();
        Ok(stack.vst3.list_entries())
    }

    /// Returns whether VST3 plugin hosting & scanning are globally enabled.
    #[must_use]
    pub fn vst3_enabled(&self) -> bool {
        self.native
            .get()
            .is_none_or(|s| s.vst3.is_enabled())
    }

    /// Enables or disables VST3 plugin hosting & scanning, re-materializing active DSP state if needed.
    pub fn set_vst3_enabled(&self, enabled: bool) {
        if let Some(stack) = self.native.get() {
            stack.vst3.set_enabled(enabled);
            let rack = stack.dsp.rack_state();
            if rack
                .graph
                .nodes
                .iter()
                .any(|n| n.node_type == tae::types::DspNodeType::Vst3Plugin)
            {
                let _ = stack.dsp.apply_state(rack.processing, rack.graph, false);
            }
        }
    }

    /// Returns currently cataloged VST3 plugins.
    pub fn vst3_entries(&self) -> Vec<tae::Vst3PluginEntry> {
        self.native
            .get()
            .map(|s| s.vst3.list_entries())
            .unwrap_or_default()
    }

    /// Returns configured VST3 scan directories.
    pub fn vst3_scan_roots(&self) -> Vec<PathBuf> {
        self.native
            .get()
            .map(|s| s.vst3.scan_roots())
            .unwrap_or_default()
    }

    /// Adds a VST3 scan root directory.
    pub fn add_vst3_scan_root(&self, root: PathBuf) {
        if let Some(stack) = self.native.get() {
            stack.vst3.add_scan_root(root);
        }
    }

    /// Removes a VST3 scan root directory.
    pub fn remove_vst3_scan_root(&self, root: &Path) {
        if let Some(stack) = self.native.get() {
            stack.vst3.remove_scan_root(root);
        }
    }

    /// Clears quarantine for a VST3 module path, class ID, or SHA-256 digest.
    pub fn unquarantine_vst3(&self, key: &str) {
        if let Some(stack) = self.native.get() {
            stack.vst3.unquarantine(key);
        }
    }

    /// Enables or disables a cataloged VST3 plugin.
    pub fn set_vst3_plugin_enabled(&self, key: &str, enabled: bool) {
        if let Some(stack) = self.native.get() {
            stack.vst3.set_plugin_enabled(key, enabled);
        }
    }

    /// Resolves the best-matching `DspScene` for the current device/track context.
    pub fn resolve_dsp_scene_for_context(
        &self,
        settings: &AppSettings,
        source_kind: Option<&str>,
        sample_rate_hz: Option<u32>,
        channel_layout: Option<&str>,
    ) -> Option<tae::DspScene> {
        let stack = self.native.get()?;
        stack.dsp.set_scenes(settings.dsp_scenes.clone());
        stack.dsp.pin_scene(settings.dsp_pinned_scene_id.clone());
        let committed = stack.router.committed_config();
        let backend = match committed.output {
            tae::types::OutputBackend::WasapiExclusive
            | tae::types::OutputBackend::WasapiShared => "wasapi",
            ref b => b.as_str(),
        }
        .to_string();
        let device_id = committed.device_id;
        stack.dsp.resolve_scene_for_context(&tae::DspSceneContext {
            device_id: Some(device_id.as_str()),
            backend: Some(backend.as_str()),
            channel_layout,
            source_kind,
            sample_rate_hz,
            genre: None,
        })
    }

    fn sync_auto_dsp_scene_if_changed(&self, stack: &NativeAudioStack, info: &PlaybackInfo) {
        let source_kind = if info.output_info.is_dsd { "dsd" } else { "pcm" };
        let layout = match info.source_channels {
            1 => "mono",
            6 => "5.1",
            8 => "7.1",
            _ => "stereo",
        };
        let committed = stack.router.committed_config();
        let backend = match committed.output {
            tae::types::OutputBackend::WasapiExclusive
            | tae::types::OutputBackend::WasapiShared => "wasapi",
            ref b => b.as_str(),
        };
        let sig = format!(
            "{}|{}|{}|{}|{}|{}",
            committed.device_id,
            backend,
            layout,
            source_kind,
            info.source_sample_rate,
            info.dsd_mode
        );
        {
            let mut prev = self.last_scene_ctx_sig.lock();
            if *prev == sig {
                return;
            }
            *prev = sig;
        }
        let ctx = tae::DspSceneContext {
            device_id: Some(committed.device_id.as_str()),
            backend: Some(backend),
            channel_layout: Some(layout),
            source_kind: Some(source_kind),
            sample_rate_hz: (info.source_sample_rate > 0).then_some(info.source_sample_rate),
            genre: None,
        };
        let matched = stack.dsp.resolve_scene_for_context(&ctx).filter(|scene| {
            stack.dsp.pinned_scene_id().as_deref() == Some(scene.id.as_str())
                || !scene.rules().is_empty()
                || scene.device_match.is_some()
                || scene.genre_match.is_some()
        });
        let rack = stack.dsp.rack_state();
        let Some(matched) = matched.filter(|scene| {
            rack.scene_id.as_deref() != Some(scene.id.as_str()) || stack.dsp.take_active_scene_dirty()
        }) else {
            // The same scene can cross from Native/DoP to PCM without a rule change.
            if let Err(error) = stack.dsp.sync_scene_transport(info) {
                self.last_scene_ctx_sig.lock().clear();
                tracing::warn!(%error, "Could not refresh DSP after transport change");
            }
            return;
        };
        stack.dsp.set_active_scene_id(Some(matched.id.clone()));
        let mut proc = rack.processing;
        if let Some(eq_en) = matched.equalizer_enabled {
            proc.eq_enabled = eq_en;
        }
        if let Some(cf_en) = matched.crossfeed_enabled {
            proc.crossfeed_enabled = cf_en;
        }
        let _ = stack.dsp.apply_state(proc, matched.graph, false);
    }

    pub(crate) fn group_automix_coordinator(&self,leader:tae::Engine)->Arc<TwilightAutoMixCoordinator>{self.automix.group_coordinator(leader,self.native.get())}
    /// Returns a non-blocking AutoMix & Demucs Stems UI projection snapshot.
    pub fn automix_snapshot(
        &self,
        settings: &AppSettings,
        live_info: Option<&PlaybackInfo>,
    ) -> AutoMixUiSnapshot {
        self.automix.snapshot(settings, live_info)
    }

    /// Ensures initial cached stem capability detection has run without forcing re-probe.
    pub fn ensure_automix_capabilities(&self) -> tae::AutoMixStemCapabilities {
        self.automix.ensure_capabilities()
    }

    /// Runs a fresh `probe.py` stem capability check across candidate directories.
    pub fn probe_automix_stems(&self) -> tae::AutoMixStemCapabilities {
        self.automix.refresh_capabilities()
    }

    /// Starts non-blocking background Demucs stem pack ZIP installation.
    pub fn start_automix_stem_install(
        &self,
        zip_path: PathBuf,
        settings_store: Arc<crate::settings::SettingsStore>,
        enable_after_install: bool,
    ) -> tae::AutoMixStemInstallStatus {
        self.automix
            .start_install(zip_path, settings_store, enable_after_install)
    }

    /// Cancels an active stem pack installation.
    pub fn cancel_automix_stem_install(&self) -> tae::AutoMixStemInstallStatus {
        self.automix.cancel_install()
    }

    /// Dismisses a finished/failed/cancelled stem pack install status banner.
    pub fn dismiss_automix_stem_install(&self) {
        self.automix.dismiss_install();
    }

    /// Clears all cached stem separation entries.
    pub fn clear_automix_stem_cache(&self) -> CoreResult<u64> {
        self.automix.clear_stem_cache()
    }

    /// Trims cached stem separation entries to `max_mib` MiB (`0` clears cache).
    pub fn trim_automix_stem_cache(&self, max_mib: u32) -> CoreResult<u64> {
        self.automix.trim_stem_cache(max_mib)
    }

    /// UI observation skips a pending transport commit instead of blocking the event loop.
    pub fn try_snapshot(&self) -> Option<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.try_lock()?;
        let win = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().cloned());
        Some(self.state_with_window(win))
    }

    /// Nonblocking UI read. The clock (including cast state), ICY title and controls
    /// are sampled on every read. Drop the returned Arc after projection so the next
    /// poll can reuse its owned window; a retained snapshot stays immutable.
    pub fn try_shared_snapshot(&self) -> Option<Arc<PlaybackCoordinatorState>> {
        let _transport = self.transport_serial.try_lock()?;
        Some(self.shared_snapshot())
    }

    // Caller holds transport_serial, so hydration and the clock belong to the same commit.
    fn shared_snapshot(&self) -> Arc<PlaybackCoordinatorState> {
        let source = self.maintainer.lock().as_ref().map(|m| m.shared_window());
        let mut cached = self.shared_snapshot.lock();
        if let Some(previous) = cached.as_mut().filter(|p| p.matches(&source)) {
            if let Some(state) = Arc::get_mut(&mut previous.state) {
                *state = self.project_state(state.window.take(), state.stream_title.take());
                return Arc::clone(&previous.state);
            }
            // A companion can read during the same frame as the main window.
            // Don't copy either queue slot when both readers see the same sample.
            let state = &previous.state;
            if state.clock == self.cast_projection(&state.window)
                && state.play_mode == *self.play_mode.read()
                && state.volume == *self.volume.read()
                && state.sleep_fade_gain == *self.sleep_fade_gain.read()
                && state.sleep_timer.as_ref() == self.sleep_timer.lock().state()
                && state.stream_title.as_deref()
                    == active_stream_title(&state.window, &self.stream_title.lock())
            {
                return Arc::clone(state);
            }
        }
        let state = Arc::new(self.state_with_window(source.as_deref().cloned()));
        *cached = Some(SharedPlaybackSnapshot { source, state: Arc::clone(&state) });
        state
    }

    /// Exposes the attached [`NativeAudioStack`] when connected to `tae::Engine`.
    pub fn native(&self) -> Option<&NativeAudioStack> {
        self.native.get()
    }

    /// Registers or clears a custom `tae::InputProvider` on the connected `tae::Engine`.
    pub fn set_input_provider(&self, provider: Option<Arc<dyn InputProvider>>) -> CoreResult<()> {
        let _transport=self.transport_serial.lock();
        *self.input_provider.write()=provider.clone();
        if let Some(stack) = self.native.get() {
            stack.engine.set_input_provider(provider)?;
        }
        Ok(())
    }
    pub(crate) fn register_external_provider_queue(&self,owner:&str,id:Option<&str>){self.provider_slots.register_external_queue(owner,&self.db,id);}

    /// Appends `items` to the active queue (creating a manual queue if none is bound),
    /// optionally starting playback on the first inserted item when `play_first` is true.
    pub fn enqueue_items(
        &self,
        items: &[QueueInsertItem],
        play_first: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if play_first {
            self.ensure_audio_recovered()?;
        }
        let _transport = self.transport_serial.lock();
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
            self.reset_ab_loop_for_entry(Some(cur), Some(dur));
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
            self.sync_native_window(&win, play_mode, true, 0.0)?;
            self.clock.lock().set_transport(
                PlaybackTransportState::Playing,
                None,
                now_epoch_ms(),
            );
        }

        Ok(self.state_with_window(Some(win)))
    }

    /// Library append starts playback only when there is no current queue entry.
    pub fn insert_library_tracks(
        &self,
        tracks: &[twilight_db::library::TrackRecord],
        next: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let items = tracks
            .iter()
            .map(|track| QueueInsertItem {
                track_id: track.id.clone(),
                snapshot_json: None,
            })
            .collect::<Vec<_>>();
        self.insert_prepared_items(&items,tracks,next,true,None)
    }
    pub(crate) fn insert_saved_member_items(&self,items:&[QueueInsertItem],next:bool,expected:&PlaybackCoordinatorState,cancel:&std::sync::atomic::AtomicBool)->CoreResult<PlaybackCoordinatorState>{self.insert_prepared_items(items,&[],next,true,Some((expected,cancel)))}
    pub(crate) fn insert_browse_next(&self,item:QueueInsertItem,expected:&PlaybackCoordinatorState,cancel:&std::sync::atomic::AtomicBool)->CoreResult<PlaybackCoordinatorState>{
        self.insert_prepared_items(&[item],&[],true,false,Some((expected,cancel)))
    }
    fn insert_prepared_items(&self,items:&[QueueInsertItem],tracks:&[twilight_db::library::TrackRecord],next:bool,start_empty:bool,fence:Option<(&PlaybackCoordinatorState,&std::sync::atomic::AtomicBool)>)->CoreResult<PlaybackCoordinatorState>{
        let _transport=self.transport_serial.lock();if items.is_empty(){return Ok(self.snapshot())}self.poll_native(now_epoch_ms())?;
        let mode=*self.play_mode.read();
        if let Some((expected,cancel))=fence{self.check_search_transport(expected,cancel)?;}
        let before = self.snapshot();
        let Some(window) = before.window else {
            let order = if mode == PlaybackOrderMode::Shuffle {
                QueueOrder::Shuffle
            } else {
                QueueOrder::Original
            };
            let queue = twilight_db::queue::create_library_queue_fenced(
                &self.db,
                None,
                items,
                order,
                Some(to_queue_play_mode(mode)),
                Some(0),
                "manual",
                None,
                tracks,
            )?;
            return self.bind_queue(&queue.id, mode, start_empty, 0.);
        };
        twilight_db::queue::edit_library_queue_fenced(
            &self.db,
            &window.queue.id,
            window.queue.revision,
            LibraryQueueEdit::Insert {
                items:items.to_vec(),
                before_entry_id: None,
                after_entry_id: if next {
                    window.current.as_ref().map(|entry| entry.entry_id.clone())
                } else {
                    None
                },
                preserve_duplicates: true,
                is_extension: false,
            },
            tracks,
        )?;
        {
            let mut guard = self.maintainer.lock();
            let maintainer = guard
                .as_mut()
                .ok_or_else(|| CoreError::NotFound("active queue".into()))?;
            maintainer.rebind_window(&self.db)?;
        }
        if window.current.is_none() {
            return self.jump_to_queue_index(0, None, start_empty);
        }
        self.poll_native(now_epoch_ms())?;
        Ok(self.snapshot())
    }

    /// Fence the web index against both the queue identity and its local revision.
    pub(crate) fn apply_remote_queue_index(&self,id:&str,revision:i64,index:usize,remove:bool)->CoreResult<()> {
        let _transport=self.transport_serial.lock();
        if !self.maintainer.lock().as_ref().is_some_and(|q|q.queue_id()==id){return Err(CoreError::Conflict("queue_changed".into()));}
        if remove {self.remove_queue_index(index,Some(revision))?;}else{self.jump_to_queue_index(index,Some(revision),true)?;}
        Ok(())
    }

    /// The phone selects the exact occurrence it read, while the transport lock
    /// prevents a desktop queue replacement between the fence and adoption.
    pub(crate) fn select_remote_occurrence(&self, id: &str, revision: i64, index: usize, occurrence: &str) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        let state = self.snapshot();
        if !state.window.as_ref().is_some_and(|w| w.queue.id == id && w.queue.revision == revision) {
            return Err(CoreError::Conflict("queue_changed".into()));
        }
        let page = read_queue_page(&self.db, id, index, 1)?;
        if page.queue.revision != revision || !page.items.first().is_some_and(|e| e.entry_id == occurrence && e.position == index) {
            return Err(CoreError::Conflict("queue_changed".into()));
        }
        self.jump_to_queue_index(index, Some(revision), true)?;
        Ok(())
    }

    /// Keep the local queue stable while a zone transfer commits its durable owner.
    /// None means the operation contains no local member.
    pub(crate) fn with_zone_transfer<T>(&self, previous:Option<&PlaybackCoordinatorState>,commit:impl FnOnce()->CoreResult<T>)->CoreResult<T>{
        let _transport=self.transport_serial.lock();
        if let Some(previous)=previous {
            self.poll_native(now_epoch_ms())?;
            let current=self.snapshot();
            let key=|s:&PlaybackCoordinatorState|s.window.as_ref().map(|w|(w.queue.id.clone(),w.queue.revision,w.queue.selected_entry_id.clone()));
            if key(&current)!=key(previous){return Err(CoreError::Conflict("声区队列已变化".into()))}
        }
        commit()
    }

    pub(crate) fn replace_remote_queue(&self, previous: Option<&twilight_db::queue::LibraryQueueSnapshot>, items: &[QueueInsertItem], index: usize, play: bool) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        let state = self.snapshot();
        let expected = previous.map(|q| (q.id.as_str(), q.revision));
        if state.window.as_ref().map(|w| (w.queue.id.as_str(), w.queue.revision)) != expected {
            return Err(CoreError::Conflict("queue_changed".into()));
        }
        self.load_tracks(items, index, state.play_mode, "remote", play)?;
        Ok(())
    }

    pub(crate) fn edit_remote_queue(&self,id:&str,revision:i64,edit:LibraryQueueEdit)->CoreResult<PlaybackCoordinatorState>{
        let _transport=self.transport_serial.lock();self.poll_native(now_epoch_ms())?;
        let (previous,window)={let mut guard=self.maintainer.lock();let owner=guard.as_mut().ok_or_else(||CoreError::NotFound("没有活动队列".into()))?;
            if owner.queue_id()!=id{return Err(CoreError::Conflict("queue_changed".into()))}
            let previous=owner.rebind_window(&self.db)?.current.as_ref().map(|e|e.entry_id.clone());
            edit_library_queue(&self.db,id,revision,edit)?;(previous,owner.rebind_window(&self.db)?.clone())};
        self.adopt_queue_edit(previous.as_deref(),window)
    }


    /// Selects queue item at `index` (optionally verifying `expected_revision`) and syncs native playback.

    pub fn jump_to_queue_index(
        &self,
        index: usize,
        expected_revision: Option<i64>,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if auto_play {
            self.ensure_audio_recovered()?;
        }
        let _transport = self.transport_serial.lock();
        let mode = *self.play_mode.read();
        let now = now_epoch_ms();
        self.finish_listening_session(now, false);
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
            self.reset_ab_loop_for_entry(Some(cur), Some(dur));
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
            self.sync_native_window(&win, mode, auto_play, 0.0)?;
            if auto_play {
                let play_now = now_epoch_ms();
                self.clock
                    .lock()
                    .set_transport(PlaybackTransportState::Playing, None, play_now);
                self.start_listening_session(cur, play_now, true);
            }
        }
        Ok(self.state_with_window(Some(win)))
    }

    pub fn jump_to_queue_entry(
        &self,
        entry_id: &str,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if auto_play {
            self.ensure_audio_recovered()?;
        }
        let _transport = self.transport_serial.lock();
        self.interrupt_desktop_stop()?;
        let (index, revision) = self.queue_entry_position(entry_id)?;
        self.jump_to_queue_index(index, Some(revision), auto_play)
    }

    pub fn remove_queue_entry(&self, entry_id: &str) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        let (index, revision) = self.queue_entry_position(entry_id)?;
        self.remove_queue_index(index, Some(revision))
    }

    fn queue_entry_position(&self, entry_id: &str) -> CoreResult<(usize, i64)> {
        let mut guard = self.maintainer.lock();
        let maintainer = guard
            .as_mut()
            .ok_or_else(|| CoreError::NotFound("no active queue".into()))?;
        let queue = maintainer.rebind_window(&self.db)?.queue.clone();
        let position: i64 = self.db.read(|connection| {
            connection
                .query_row(
                    "SELECT position FROM queue_entries WHERE queue_id=?1 AND entry_id=?2",
                    params![queue.id, entry_id],
                    |row| row.get(0),
                )
                .map_err(Into::into)
        })?;
        Ok((position as usize, queue.revision))
    }

    pub fn clear_queue(&self) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.stop_output_test();
        let window = {
            let mut guard = self.maintainer.lock();
            let Some(maintainer) = guard.as_mut() else {
                return Ok(self.state_with_window(None));
            };
            let queue = maintainer.rebind_window(&self.db)?.queue.clone();
            edit_library_queue(&self.db, &queue.id, queue.revision, LibraryQueueEdit::Clear)?;
            maintainer.rebind_window(&self.db)?.clone()
        };
        self.stop()?;
        *self.native_window.lock() = None;
        Ok(self.state_with_window(Some(window)))
    }

    pub fn clear_queue_fenced(
        &self,
        queue_id: &str,
        revision: i64,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
        let locale = self.resolved_locale();
        let current = self
            .snapshot()
            .window
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "没有活动队列", "No active queue").into(),
                )
            })?
            .queue;
        if current.id != queue_id || current.revision != revision {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "播放队列已变化，请刷新后重试",
                    "Playback queue changed; refresh and retry",
                )
                .into(),
            ));
        }
        self.clear_queue()
    }

    /// Undo only the queue/revision observed by the caller. Cursor changes invalidate history.
    pub fn undo_queue(
        &self,
        queue_id: &str,
        expected_revision: i64,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.resolved_locale();
        let _transport = self.transport_serial.lock();
        // Settle a natural boundary before applying the caller's revision fence.
        self.poll_native(now_epoch_ms())?;
        let (previous, window) = {
            let mut guard = self.maintainer.lock();
            let maintainer = guard.as_mut().ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "没有活动队列", "No active queue").into(),
                )
            })?;
            if maintainer.queue_id() != queue_id {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "播放队列已变化，请刷新后重试",
                        "Playback queue changed; refresh and retry",
                    )
                    .into(),
                ));
            }
            let previous = maintainer
                .rebind_window(&self.db)?
                .current
                .as_ref()
                .map(|entry| entry.entry_id.clone());
            edit_library_queue(
                &self.db,
                queue_id,
                expected_revision,
                LibraryQueueEdit::Undo,
            )?;
            (previous, maintainer.rebind_window(&self.db)?.clone())
        };
        let previous_mode = *self.play_mode.read();
        if let Some(mode) = window.queue.play_mode
            && mode != to_queue_play_mode(previous_mode)
        {
            *self.play_mode.write() = match mode {
                QueuePlayMode::Sequential => PlaybackOrderMode::Sequential,
                QueuePlayMode::Loop => PlaybackOrderMode::ListLoop,
                QueuePlayMode::RepeatOne => PlaybackOrderMode::Repeat,
                QueuePlayMode::Shuffle => PlaybackOrderMode::Shuffle,
            };
        }
        let state = self.adopt_queue_edit(previous.as_deref(), window)?;
        if state.play_mode != previous_mode {
            self.remember_play_mode(state.play_mode)?;
        }
        Ok(state)
    }

    fn adopt_queue_edit(
        &self,
        previous_entry: Option<&str>,
        window: QueuePlaybackWindow,
    ) -> CoreResult<PlaybackCoordinatorState> {
        if window.current.as_ref().map(|entry| entry.entry_id.as_str()) == previous_entry {
            // Refresh native lookahead without loading, playing or seeking the current decoder.
            self.poll_native(now_epoch_ms())?;
        } else {
            self.stop()?;
            *self.native_window.lock() = None;
            if let Some(current) = &window.current {
                self.reset_ab_loop_for_entry(Some(current), None);
                // A structural edit chooses a paused row; only explicit Play resolves its audio.
                self.clock.lock().begin(
                    PlaybackClockTransition {
                        track_id: current.track_id.clone(),
                        position: 0.,
                        duration: Some(entry_duration_seconds(current)),
                        rate: Some(1.),
                        state: Some(PlaybackTransportState::Paused),
                    },
                    now_epoch_ms(),
                );
            }
        }
        Ok(self.state_with_window(Some(window)))
    }

    /// Removes queue item at `index` (optionally verifying `expected_revision`).
    pub fn remove_queue_index(
        &self,
        index: usize,
        expected_revision: Option<i64>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let _transport = self.transport_serial.lock();
        self.poll_native(now_epoch_ms())?;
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

        self.adopt_queue_edit(prev_entry_id.as_deref(), win)
    }

    /// Exposes the underlying `AudioAnalysisPool` when `NativeAudioStack` is wired.
    pub fn analysis_pool(&self) -> Option<&Arc<AudioAnalysisPool>> {
        self.native.get().map(|n| &n.analysis_pool)
    }

    pub fn current_favorite(&self) -> CoreResult<bool> {
        let state = self.snapshot();
        let Some(entry) = state.window.as_ref().and_then(|w| w.current.as_ref()) else {
            return Ok(false);
        };
        self.entry_favorite(entry)
    }

    pub(crate) fn entry_favorite(&self, entry: &QueueEntryView) -> CoreResult<bool> {
        let track = self.db.read(|conn| twilight_db::queue_playlist::snapshot(conn, entry))?;
        Ok(twilight_db::music_search::favorite_states(&self.db, &[track])?[0])
    }

    pub(crate) fn toggle_entry_favorite(&self,expected:&str)->CoreResult<bool>{
        let _serial=self.transport_serial.lock();
        if self.snapshot().window.as_ref().and_then(|w|w.current.as_ref()).map(|e|e.entry_id.as_str())!=Some(expected){
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.resolved_locale(),
                    "播放条目已变化",
                    "Playback item has changed",
                )
                .into(),
            ));
        }
        self.toggle_current_favorite()
    }
    pub fn toggle_current_favorite(&self) -> CoreResult<bool> {
        let _transport = self.transport_serial.lock();
        let state = self.snapshot();
        let entry = state
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        self.resolved_locale(),
                        "当前没有歌曲",
                        "No track is currently active",
                    )
                    .into(),
                )
            })?;
        let revision = twilight_db::library::get_browse_revision(&self.db, "library")?;
        let (track, versions) = self.db.read(|conn| {
            Ok((
                twilight_db::queue_playlist::snapshot(conn, entry)?,
                twilight_db::music_search::read_versions(conn)?.0,
            ))
        })?;
        let liked = !twilight_db::music_search::favorite_states(&self.db, std::slice::from_ref(&track))?[0];
        twilight_db::music_search::set_favorites(
            &self.db,
            &[track],
            revision,
            &versions,
            liked,
            &std::sync::atomic::AtomicBool::new(false),
        )?;
        Ok(liked)
    }

    /// Reads live [`PlaybackInfo`] directly from native `tae::Engine` if attached.
    pub fn native_playback_info(&self) -> CoreResult<Option<PlaybackInfo>> {
        let Some(stack) = self.native.get() else {
            return Ok(None);
        };
        stack.engine.playback_info().map(Some).map_err(Into::into)
    }

    /// Reuses the coordinator's last host poll for presentation. Queue metadata
    /// only consumes decoder facts from the same acknowledged occurrence.
    pub fn observed_native_playback_info(
        &self,
        entry_id: Option<&str>,
    ) -> Option<Arc<PlaybackInfo>> {
        let stack = self.native.get()?;
        let cached = self.observed_native.lock();
        let cached = cached.as_ref()?;
        if cached.generation != stack.engine.generation()
            || entry_id.is_some() && cached.entry_id.as_deref() != entry_id
        {
            return None;
        }
        Some(Arc::clone(&cached.info))
    }

    fn is_automatic_queue(&self, queue_id: &str) -> bool {
        self.db
            .read(|c| {
                let row: Option<(String, Option<String>)> = c
                    .query_row(
                        "SELECT source_kind, json_extract(source_meta_json, '$.personalized.key') FROM queues WHERE id = ?1",
                        params![queue_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                Ok(row.is_some_and(|(kind, key)| {
                    kind == "streaming"
                        && matches!(key.as_deref(), Some("fm" | "radar" | "heart"))
                }))
            })
            .unwrap_or(false)
    }

    fn preferences_revision(&self) -> (i64, i64, i64) {
        self.db
            .read(|c| {
                let meta_rev: i64 = c
                    .query_row(
                        "SELECT COALESCE(MAX(revision), 0) FROM browse_revisions WHERE scope IN ('metadata', 'preferences')",
                        [],
                        |r| r.get(0),
                    )
                    .optional()?
                    .unwrap_or(0);
                let (ban_count, ban_rev): (i64, i64) = c
                    .query_row(
                        "SELECT COUNT(*), COALESCE(MAX(revision), 0) FROM personal_preference_values WHERE state = 'ban'",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?
                    .unwrap_or((0, 0));
                Ok((meta_rev, ban_count, ban_rev))
            })
            .unwrap_or((0, 0, 0))
    }

    fn filter_automatic_entries(&self, entries: &[QueueEntryView]) -> CoreResult<Vec<bool>> {
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let mut results = vec![true; entries.len()];
        let mut local_indices = Vec::new();
        let mut local_ids = Vec::new();
        let mut snap_indices = Vec::new();
        let mut snap_values = Vec::new();

        for (idx, entry) in entries.iter().enumerate() {
            if entry.track.is_some() || entry.snapshot_json.is_none() {
                local_indices.push(idx);
                local_ids.push(entry.track_id.clone());
            } else if let Some(raw) = entry.snapshot_json.as_deref() {
                if let Ok(mut val) = serde_json::from_str::<serde_json::Value>(raw) {
                    if !val.get("id").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty())
                        && let Some(obj) = val.as_object_mut()
                    {
                        obj.insert("id".into(), serde_json::Value::String(entry.track_id.clone()));
                    }
                    snap_indices.push(idx);
                    snap_values.push(val);
                } else {
                    local_indices.push(idx);
                    local_ids.push(entry.track_id.clone());
                }
            }
        }

        for (chunk_idx, chunk_ids) in local_indices.chunks(200).zip(local_ids.chunks(200)) {
            match self
                .db
                .read(|c| twilight_db::music_preferences::automatic_eligibility_for_local_ids(c, chunk_ids))
            {
                Ok(mask) => {
                    for (i, allowed) in chunk_idx.iter().zip(mask) {
                        results[*i] = allowed;
                    }
                }
                Err(twilight_db::DbError::NotFound(_)) => {
                    for (i, single_id) in chunk_idx.iter().zip(chunk_ids.iter()) {
                        let allowed = self.db.read(|c| {
                            match twilight_db::music_preferences::automatic_eligibility_for_local_ids(
                                c,
                                std::slice::from_ref(single_id),
                            ) {
                                Ok(v) => Ok(v.into_iter().next().unwrap_or(false)),
                                Err(twilight_db::DbError::NotFound(_)) => Ok(false),
                                Err(e) => Err(e),
                            }
                        })?;
                        results[*i] = allowed;
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }

        for (chunk_idx, chunk_vals) in snap_indices.chunks(200).zip(snap_values.chunks(200)) {
            let mask = twilight_db::music_preferences::automatic_eligibility(&self.db, chunk_vals)?;
            for (i, allowed) in chunk_idx.iter().zip(mask) {
                results[*i] = allowed;
            }
        }

        Ok(results)
    }

    fn is_entry_automatically_eligible(&self, entry: &QueueEntryView) -> CoreResult<bool> {
        Ok(self
            .filter_automatic_entries(std::slice::from_ref(entry))?
            .into_iter()
            .next()
            .unwrap_or(true))
    }

    fn find_eligible_automatic_entry(
        &self,
        queue: &twilight_db::queue::LibraryQueueSnapshot,
        direction: i32,
        wrap: bool,
        _budget: usize,
    ) -> CoreResult<Option<QueueEntryView>> {
        const PAGE_SIZE: usize = 200;
        let total = queue.total;
        if total == 0 {
            return Ok(None);
        }
        let anchor = queue.index;
        let mut visited = std::collections::HashSet::new();

        let scan_forward_range = |start: usize, end: usize, visited: &mut std::collections::HashSet<usize>| -> CoreResult<Option<QueueEntryView>> {
            let mut offset = start;
            while offset < end {
                let take = (end - offset).min(PAGE_SIZE);
                let page = read_queue_page(&self.db, &queue.id, offset, take)?;
                if page.items.is_empty() {
                    break;
                }
                let mut batch = Vec::with_capacity(page.items.len());
                for (i, entry) in page.items.into_iter().enumerate() {
                    if visited.insert(offset + i) {
                        batch.push(entry);
                    }
                }
                if !batch.is_empty() {
                    let mask = self.filter_automatic_entries(&batch)?;
                    if let Some(found) = batch.into_iter().zip(mask).find_map(|(e, ok)| ok.then_some(e)) {
                        return Ok(Some(found));
                    }
                }
                offset += take;
            }
            Ok(None)
        };

        let scan_backward_range = |start: usize, end: usize, visited: &mut std::collections::HashSet<usize>| -> CoreResult<Option<QueueEntryView>> {
            let mut cursor_end = end;
            while cursor_end > start {
                let take = (cursor_end - start).min(PAGE_SIZE);
                let page_start = cursor_end - take;
                let page = read_queue_page(&self.db, &queue.id, page_start, take)?;
                if page.items.is_empty() {
                    break;
                }
                let mut batch = Vec::with_capacity(page.items.len());
                for (i, entry) in page.items.into_iter().enumerate().rev() {
                    if visited.insert(page_start + i) {
                        batch.push(entry);
                    }
                }
                if !batch.is_empty() {
                    let mask = self.filter_automatic_entries(&batch)?;
                    if let Some(found) = batch.into_iter().zip(mask).find_map(|(e, ok)| ok.then_some(e)) {
                        return Ok(Some(found));
                    }
                }
                cursor_end = page_start;
            }
            Ok(None)
        };

        if direction >= 0 {
            let after_start = if anchor < 0 { 0 } else { (anchor as usize) + 1 };
            if after_start < total
                && let Some(found) = scan_forward_range(after_start, total, &mut visited)?
            {
                return Ok(Some(found));
            }
            if wrap && anchor > 0 {
                let wrap_end = (anchor as usize).min(total);
                if let Some(found) = scan_forward_range(0, wrap_end, &mut visited)? {
                    return Ok(Some(found));
                }
            }
        } else {
            let cur_pos = if anchor < 0 { total } else { (anchor as usize).min(total) };
            if cur_pos > 0
                && let Some(found) = scan_backward_range(0, cur_pos, &mut visited)?
            {
                return Ok(Some(found));
            }
            if wrap && cur_pos + 1 < total
                && let Some(found) = scan_backward_range(cur_pos + 1, total, &mut visited)?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    fn step_queue(&self, direction: i32, auto_play: bool) -> CoreResult<PlaybackCoordinatorState> {
        let now = now_epoch_ms();
        self.finish_listening_session(now, false);
        let mode = *self.play_mode.read();
        let wrap = matches!(
            mode,
            PlaybackOrderMode::ListLoop | PlaybackOrderMode::Shuffle
        );
        let win = {
            let mut guard = self.maintainer.lock();
            let Some(maint) = guard.as_mut() else {
                return Ok(self.state_with_window(None));
            };
            let cur_snap = maint.rebind_window(&self.db)?.queue.clone();
            if self.is_automatic_queue(&cur_snap.id) {
                let target = self
                    .find_eligible_automatic_entry(&cur_snap, direction, wrap, 100)?
                    .ok_or_else(|| {
                        CoreError::NotFound(
                            crate::i18n::pick(
                                self.resolved_locale(),
                                "当前自动播放队列中暂无可用歌曲",
                                "No available tracks in the current autoplay queue",
                            )
                            .into(),
                        )
                    })?;
                let _ = edit_library_queue(
                    &self.db,
                    maint.queue_id(),
                    cur_snap.revision,
                    LibraryQueueEdit::Select {
                        entry_id: target.entry_id,
                    },
                )?;
            } else {
                let _ = edit_library_queue(
                    &self.db,
                    maint.queue_id(),
                    cur_snap.revision,
                    LibraryQueueEdit::Step { direction, wrap },
                )?;
            }
            maint.rebind_window(&self.db)?.clone()
        };

        if let Some(ref cur) = win.current {
            let dur = entry_duration_seconds(cur);
            self.reset_ab_loop_for_entry(Some(cur), Some(dur));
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
            self.sync_native_window(&win, mode, auto_play, 0.0)?;
            if auto_play {
                let play_now = now_epoch_ms();
                self.clock
                    .lock()
                    .set_transport(PlaybackTransportState::Playing, None, play_now);
                self.start_listening_session(cur, play_now, true);
            }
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
        self.sync_native_window_inner(win, mode, auto_play, start_position_sec, true)
    }
    fn sync_native_window_inner(
        &self,
        win: &QueuePlaybackWindow,
        mode: PlaybackOrderMode,
        auto_play: bool,
        start_position_sec: f64,
        count_start: bool,
    ) -> CoreResult<()> {
        if self.is_managed_cast(){
            if let Some(cur)=&win.current { *self.cast_route.pending.lock()=Some((cur.entry_id.clone(),auto_play,start_position_sec)); self.cast_route.wake.notify_one(); }
            return Ok(());
        }
        let Some(stack) = self.native.get() else {
            if count_start {
                *self.last_played_entry.lock() = None;
            }
            if count_start && auto_play && let Some(current) = &win.current {
                self.record_played_entry(current, mode, now_epoch_ms());
            }
            return Ok(());
        };
        // The queue clock is restored before the runtime discovers providers. Keep the
        // paused position without handing an unresolved capability to the decoder.
        if !auto_play && !self.provider_slots.attached.load(std::sync::atomic::Ordering::Acquire)
          && (matches!(win.queue.source_kind.as_str(),"legacy"|"electron-active") || win.current.as_ref().and_then(crate::hub::provider_audio::source).is_some()){
            self.automix.invalidate(Some(stack), "new_preparation");
            self.provider_slots.bind(win);*self.native_window.lock()=None;return Ok(());
        }
        self.automix.invalidate(Some(stack), "new_preparation");
        *self.native_window.lock() = None;
        *self.stream_title.lock() = None;
        let mut base_items = NativeBaseItems::default();
        let items = self.native_items(win, mode, &mut base_items);
        if items.is_empty() {
            return Ok(());
        }
        let gen_start = stack.engine.generation();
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
        let info = stack.engine.playback_info()?;
        if stack.engine.generation() != gen_start {
            *self.native_window.lock() = None;
            return Err(tae::TaeError::EngineOperation(
                "audio host restarted during window sync".into(),
            )
            .into());
        }
        self.last_engine_generation
            .store(gen_start, Ordering::Release);
        self.engine_events
            .lock()
            .drain_stale_crash_events(gen_start);
        let pref_rev = self.preferences_revision();
        *self.native_window.lock() = Some(NativeWindowCursor {
            items,
            base_items,
            stream_kind: None,
            revision: info.queue_revision,
            mode: native_mode.into(),
            failed: false,
            terminal_boundary: false,
            track_serial: info.natural_boundaries.track_serial,
            queue_serial: info.natural_boundaries.queue_serial,
            preferences_rev: pref_rev,
        });
        if count_start {
            *self.last_played_entry.lock() = None;
        }
        self.reapply_active_ab_loop(stack);
        if count_start && auto_play && let Some(current) = &win.current {
            self.record_played_entry(current, mode, now_epoch_ms());
        }
        Ok(())
    }

    fn native_record_item(&self,entry:&QueueEntryView)->TaeQueueItem{
        let mut item = build_tae_queue_item(&self.db, entry);
        self.apply_original_source(entry, &mut item);
        item
    }

    fn apply_original_source(&self, entry: &QueueEntryView, item: &mut TaeQueueItem) {
        if let Some(source) = self.provider_slots.original_source(entry) {
            item.source = source;
            item.sub_track = None;
        }
    }

    fn native_items(
        &self,
        win: &QueuePlaybackWindow,
        mode: PlaybackOrderMode,
        base_items: &mut NativeBaseItems,
    ) -> Vec<TaeQueueItem> {
        let is_auto = win.queue.source_kind == "streaming" && self.is_automatic_queue(&win.queue.id);
        self.native_items_for_queue(win, mode, is_auto, base_items)
    }

    fn native_items_for_queue(
        &self,
        win: &QueuePlaybackWindow,
        mode: PlaybackOrderMode,
        is_auto: bool,
        base_items: &mut NativeBaseItems,
    ) -> Vec<TaeQueueItem> {
        self.provider_slots.bind(win);
        base_items.refresh(&self.db);
        let mut items = Vec::with_capacity(2);
        let mut add_item = |entry: &QueueEntryView, logical_end: bool| {
            let mut item = base_items.item(items.len(), &self.db, entry);
            self.apply_original_source(entry, &mut item);
            self.loudnorm.overlay(&mut item);
            item.logical_queue_end = Some(logical_end);
            items.push(item);
        };
        if !is_auto {
            for entry in win.current.iter().chain(win.next.iter().filter(|next| {
                win.current
                    .as_ref()
                    .is_none_or(|c| c.entry_id != next.entry_id)
            })) {
                add_item(
                    entry,
                    mode != PlaybackOrderMode::Repeat && entry.position + 1 == win.queue.total,
                );
            }
            return items;
        }

        let wrap = matches!(
            mode,
            PlaybackOrderMode::ListLoop | PlaybackOrderMode::Shuffle
        );
        let next_eligible = if mode == PlaybackOrderMode::Repeat {
            None
        } else if let Some(next) = win
            .next
            .as_ref()
            .filter(|next| win.current.as_ref().is_none_or(|c| c.entry_id != next.entry_id))
            && self.is_entry_automatically_eligible(next).unwrap_or(true)
        {
            Some(next.clone())
        } else {
            self.find_eligible_automatic_entry(&win.queue, 1, wrap, 100)
                .ok()
                .flatten()
                .filter(|next| win.current.as_ref().is_none_or(|c| c.entry_id != next.entry_id))
        };

        if let Some(current) = &win.current {
            add_item(
                current,
                mode != PlaybackOrderMode::Repeat
                    && (current.position + 1 == win.queue.total || next_eligible.is_none() && !wrap),
            );
        }
        if let Some(next) = &next_eligible {
            add_item(
                next,
                mode != PlaybackOrderMode::Repeat && next.position + 1 == win.queue.total,
            );
        }
        items
    }

    fn drain_host_crash_events(&self, min_gen: u64) -> bool {
        self.engine_events.lock().drain_has_crash(min_gen)
    }

    fn handle_native_host_crash(&self, stack: &NativeAudioStack, new_gen: u64, now_ms: i64) {
        self.last_engine_generation.store(new_gen, Ordering::Release);
        *self.native_window.lock() = None;
        *self.stream_title.lock() = None;
        self.automix.invalidate(Some(stack), "service_changed");
        let snap = self.clock.lock().snapshot().clone();
        if matches!(
            snap.state,
            PlaybackTransportState::Playing
                | PlaybackTransportState::Loading
                | PlaybackTransportState::Stalled
        ) {
            self.pause_listening_session(now_ms);
            let live_pos = self.clock.lock().position_at(now_ms);
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: snap.track_id.clone(),
                    position: live_pos,
                    duration: Some(snap.duration),
                    rate: Some(snap.rate),
                    state: Some(if snap.track_id.is_empty() {
                        PlaybackTransportState::Idle
                    } else {
                        PlaybackTransportState::Paused
                    }),
                },
                now_ms,
            );
        }
    }

    fn poll_hotplug_if_due(&self, stack: &NativeAudioStack, info: &PlaybackInfo, now_ms: i64) {
        let committed = stack.router.committed_config();
        let interval_ms = if tae::router::is_default_device_alias(&committed.device_id) {
            1_000
        } else {
            5_000
        };
        let diag_sig = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            info.output_info.actual_backend,
            info.output_info.actual_device_name,
            info.output_info.device_path_kind,
            info.diagnostics.device_lost_count,
            info.diagnostics.driver_restart_count,
            info.diagnostics.driver_xrun_count,
            info.device_recovered,
            info.recovery_count,
        );
        let should_poll = {
            let mut state = self.hotplug.lock();
            match state.last_poll_at_ms {
                None => {
                    state.last_poll_at_ms = Some(now_ms);
                    state.last_diag_signature = diag_sig;
                    true
                }
                Some(last_ms) => {
                    let diag_changed = state.last_diag_signature != diag_sig;
                    let elapsed = now_ms.saturating_sub(last_ms);
                    if diag_changed || elapsed >= interval_ms {
                        state.last_poll_at_ms = Some(now_ms);
                        state.last_diag_signature = diag_sig;
                        true
                    } else {
                        false
                    }
                }
            }
        };
        if should_poll {
            match stack.router.sync_hotplug() {
                Ok(tae::HotplugAction::DeviceDisconnected { missing_device_id }) => {
                    *self.route_warning.lock() = Some(match self.resolved_locale() {
                        crate::i18n::AppLocale::ZhCn => {
                            format!("音频输出设备已断开: {missing_device_id}")
                        }
                        crate::i18n::AppLocale::EnUs => {
                            format!("Audio output device disconnected: {missing_device_id}")
                        }
                    });
                }
                Ok(
                    tae::HotplugAction::FollowDefault { .. }
                    | tae::HotplugAction::DeviceRebound { .. },
                ) => {
                    *self.route_warning.lock() = None;
                }
                Ok(tae::HotplugAction::Unchanged) => {}
                Err(err) => {
                    tracing::debug!(error = %err, "sync_hotplug failed during poll_native");
                }
            }
        }
    }

    /// Adopts native progress and natural advancement. An acknowledged rebind replaces only
    /// lookahead; it never calls load/play/seek on a stream already owned by the engine.
    fn poll_native(&self, now_ms: i64) -> CoreResult<()> {
        if self.is_managed_cast() {
            *self.observed_native.lock() = None;
            return Ok(());
        }
        let Some(stack) = self.native.get() else {
            return Ok(());
        };
        let expected_gen = self.last_engine_generation.load(Ordering::Acquire);
        let saw_crash = self.drain_host_crash_events(expected_gen);
        let gen_now = stack.engine.generation();
        if saw_crash || gen_now != expected_gen {
            self.handle_native_host_crash(stack, gen_now, now_ms);
            return Ok(());
        }
        let epoch = self.clock.lock().snapshot().epoch;
        let info = match stack.engine.playback_info() {
            Ok(info) => Arc::new(info),
            Err(err) => {
                *self.observed_native.lock() = None;
                let gen_after = stack.engine.generation();
                let post_crash = self.drain_host_crash_events(expected_gen);
                if post_crash
                    || gen_after != expected_gen
                    || stack.engine.host_unavailable_reason().is_some()
                    || matches!(
                        err,
                        tae::TaeError::NotInitialized
                            | tae::TaeError::ProcessFailed { .. }
                            | tae::TaeError::Io(_)
                            | tae::TaeError::EngineOperation(_)
                    )
                {
                    self.handle_native_host_crash(stack, gen_after, now_ms);
                    return Ok(());
                }
                return Err(err.into());
            }
        };
        self.automix.sync_native_info(&info);
        self.sync_auto_dsp_scene_if_changed(stack, &info);
        self.poll_hotplug_if_due(stack, &info, now_ms);
        let mut cursor_guard = self.native_window.lock();
        let entry_id = cursor_guard
            .as_ref()
            .filter(|cursor| !cursor.failed && cursor.revision == info.queue_revision)
            .and_then(|cursor| cursor.items.get(usize::try_from(info.queue_index).ok()?))
            .filter(|item| item.source == info.source)
            .map(|item| item.id.clone());
        *self.observed_native.lock() = Some(NativePlaybackObservation {
            generation: gen_now,
            entry_id,
            info: Arc::clone(&info),
        });
        let Some(cursor) = cursor_guard.as_mut() else {
            return Ok(());
        };
        if cursor.failed
            || info.queue_revision != cursor.revision
            || self.clock.lock().snapshot().epoch != epoch
        {
            return Ok(());
        }
        let Some(item) = usize::try_from(info.queue_index)
            .ok()
            .and_then(|i| cursor.items.get(i))
        else {
            return Ok(());
        };
        if info.source != item.source {
            return Ok(());
        }
        let mode = *self.play_mode.read();
        let (win, advanced, is_auto) = {
            let mut guard = self.maintainer.lock();
            let Some(maintainer) = guard.as_mut() else {
                return Ok(());
            };
            let win = maintainer.shared_window();
            let is_auto = win.queue.source_kind == "streaming" && self.is_automatic_queue(&win.queue.id);
            let advanced = win.current.as_ref().is_none_or(|c| c.entry_id != item.id);
            if advanced {
                let expected_next = win
                    .next
                    .as_ref()
                    .is_some_and(|next| next.entry_id == item.id)
                    || (is_auto && cursor.items.get(1).is_some_and(|n| n.id == item.id));
                if !expected_next {
                    return Err(CoreError::Conflict(
                        "native occurrence is outside the acknowledged SQLite window".into(),
                    ));
                }
                edit_library_queue(
                    &self.db,
                    &win.queue.id,
                    win.queue.revision,
                    LibraryQueueEdit::Select {
                        entry_id: item.id.clone(),
                    },
                )?;
                maintainer.rebind_window(&self.db)?;
                (maintainer.shared_window(), true, is_auto)
            } else {
                (win, false, is_auto)
            }
        };
        let Some(current) = &win.current else {
            *self.stream_title.lock() = None;
            return Ok(());
        };
        {
            let title = info.stream_title.trim();
            let live = !title.is_empty()
                && NativeStreamKind::is_live(&mut cursor.stream_kind, &win, info.duration);
            let mut cached = self.stream_title.lock();
            if !live {
                *cached = None;
            } else if cached.as_ref().is_none_or(|(id, text)| *id != current.entry_id || text != title) {
                *cached = Some((current.entry_id.clone(), title.to_owned()));
            }
        }
        let boundary = info.natural_boundaries.track_serial > cursor.track_serial;
        if is_auto
            && (advanced || (boundary && mode == PlaybackOrderMode::Repeat))
            && !self.is_entry_automatically_eligible(current).unwrap_or(true)
        {
            drop(cursor_guard);
            let _ = self.step_queue(1, true);
            return Ok(());
        }
        self.bpm.observe(current,&info.source,info.state==PlaybackState::Playing,&stack.analysis_pool);
        if let Some(settings)=stack.dsp.try_loudnorm_settings(){self.loudnorm.observe(item,settings,&info,&stack.analysis_pool);}
        // Native emits this only for the acknowledged logical end marker.
        let queue_end = info.natural_boundaries.queue_serial > cursor.queue_serial;
        if boundary && !advanced && win.next.is_none() && mode != PlaybackOrderMode::Repeat {
            cursor.terminal_boundary = true;
        }
        let clock_state = self.clock.lock().snapshot().state;
        let transport = match info.state {
            PlaybackState::Playing => PlaybackTransportState::Playing,
            PlaybackState::Paused => PlaybackTransportState::Paused,
            PlaybackState::Buffering => PlaybackTransportState::Loading,
            PlaybackState::Error => PlaybackTransportState::Stalled,
            PlaybackState::Stopped
                if cursor.terminal_boundary || clock_state == PlaybackTransportState::Ended =>
            {
                PlaybackTransportState::Ended
            }
            PlaybackState::Stopped if clock_state == PlaybackTransportState::Paused => {
                PlaybackTransportState::Paused
            }
            PlaybackState::Stopped => PlaybackTransportState::Idle,
        };
        if advanced || (boundary && mode == PlaybackOrderMode::Repeat) {
            if advanced {
                self.reset_ab_loop_for_entry(Some(current), Some(info.duration));
            }
            self.finish_listening_session(now_ms, boundary);
            self.clock.lock().begin(
                PlaybackClockTransition {
                    track_id: current.track_id.clone(),
                    position: info.position,
                    duration: Some(info.duration),
                    rate: Some(info.playback_rate),
                    state: Some(transport),
                },
                now_ms,
            );
            *self.last_played_entry.lock() = None;
            self.record_played_entry(current, mode, now_ms);
            if transport == PlaybackTransportState::Playing {
                self.start_listening_session(current, now_ms, true);
            }
        } else {
            let (expected_rewind, soft_loop_seek) = {
                let mut clock = self.clock.lock();
                let prev_obs = clock.last_observed_position();
                let epoch = clock.snapshot().epoch;
                let (rewind_ok, soft_a) = {
                    let ab = self.ab_loop.lock();
                    let rew = ab.is_wraparound_rewind(prev_obs, info.position);
                    let st = ab.current();
                    let soft = if st.mode == AbLoopMode::Soft
                        && transport == PlaybackTransportState::Playing
                    {
                        st.a.zip(st.b)
                            .filter(|&(_, b)| info.position + 0.02 >= b)
                            .map(|(a, _)| a)
                    } else {
                        None
                    };
                    (rew, soft)
                };
                clock.ingest(PlaybackClockSample {
                    track_id: current.track_id.clone(),
                    epoch,
                    position: info.position,
                    duration: Some(info.duration),
                    rate: Some(info.playback_rate),
                    state: Some(transport),
                    sampled_at_ms: now_ms,
                    source: PlaybackSampleSource::NativeInfo,
                    expected_rewind: rewind_ok,
                });
                (rewind_ok, soft_a)
            };
            if expected_rewind
                && let Some(session) = self.listening_tracker.lock().as_mut()
            {
                session.last_position_sec = info.position;
            }
            if let Some(target_a) = soft_loop_seek {
                cursor.track_serial = info.natural_boundaries.track_serial;
                cursor.queue_serial = info.natural_boundaries.queue_serial;
                drop(cursor_guard);
                let _ = self.seek_internal(target_a, false);
                return Ok(());
            }
        }
        // A progress tick (including an A–B rewind) is not a bookmark write.
        if clock_state == PlaybackTransportState::Playing && transport != PlaybackTransportState::Playing && !boundary && !advanced && !cursor.terminal_boundary {
            self.pause_listening_session(now_ms);
        }
        cursor.track_serial = info.natural_boundaries.track_serial;
        cursor.queue_serial = info.natural_boundaries.queue_serial;
        let pref_rev = if is_auto {
            self.preferences_revision()
        } else {
            cursor.preferences_rev
        };
        let items = self.native_items_for_queue(&win, mode, is_auto, &mut cursor.base_items);
        let native_mode = to_native_play_mode_str(mode);
        let mut rebound_items = false;
        if cursor.items != items || cursor.mode != native_mode || cursor.preferences_rev != pref_rev {
            let items_changed = cursor.items != items;
            cursor.failed = true;
            if !stack
                .engine
                .rebind_queue(&items, 0, native_mode, Some(item), info.queue_index)?
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        self.resolved_locale(),
                        "原生队列已变化，后台续播衔接未完成",
                        "Native queue changed; background transition did not complete",
                    )
                    .into(),
                ));
            }
            cursor.items = items;
            cursor.revision = stack.engine.queue_state()?.revision;
            cursor.mode = native_mode.into();
            cursor.preferences_rev = pref_rev;
            cursor.failed = false;
            if items_changed {
                self.automix
                    .invalidate_if_active(Some(stack), "next_source_changed");
                rebound_items = true;
            }
        }
        if !rebound_items {
            if win.next.is_some() && cursor.items.len() >= 2 {
                self.automix
                    .observe(stack, &win, &cursor.items[0], &cursor.items[1], &info);
            } else {
                self.automix
                    .invalidate_if_active(Some(stack), "new_preparation");
            }
        }
        self.record_played_entry(current, mode, now_ms);
        if transport == PlaybackTransportState::Ended {
            self.finish_listening_session(now_ms, cursor.terminal_boundary);
        }
        drop(cursor_guard);
        if boundary {
            let mut timer = self.sleep_timer.lock();
            let at = if timer
                .state()
                .is_some_and(|s| s.mode == SleepTimerMode::QueueEnd)
            {
                info.natural_boundaries.queue_time_ms
            } else {
                info.natural_boundaries.track_time_ms
            };
            let action = timer.on_boundary(queue_end, at as i64);
            drop(timer);
            match action {
                SleepTimerAction::StopNow => self.finish_desktop_stop(now_ms)?,
                SleepTimerAction::PauseNow => {
                    self.pause()?;
                }
                SleepTimerAction::FadeGain(gain) => self.apply_sleep_fade_gain(gain)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn apply_sleep_fade_gain(&self, ratio: f64) -> CoreResult<()> {
        let r = ratio.clamp(0., 1.);
        if let Some(stack) = self.native.get() {
            stack.router.set_desired_volume(self.song_gain(*self.volume.read(),r))?;
        }
        *self.sleep_fade_gain.write() = r;
        Ok(())
    }

    fn build_listening_session(
        &self,
        entry: &QueueEntryView,
        now_ms: i64,
        is_playing: bool,
    ) -> ActiveListeningSession {
        if let Some(ref tr) = entry.track {
            let source = if tr.source.trim().is_empty() {
                "local".to_string()
            } else {
                tr.source.clone()
            };
            let cover = tr.cover_ref.clone();
            let cover_source = tr.cover_source.clone().or_else(|| {
                cover.as_ref().map(|_| source.clone())
            });
            let stat_key = if !tr.logical_track_key.trim().is_empty() {
                tr.logical_track_key.clone()
            } else {
                get_logical_track_key(&entry.track_id, &tr.title, &tr.artist)
            };
            let format = tr.codec.trim().to_ascii_uppercase();
            let snapshot_json = serde_json::json!({
                "id": tr.id,
                "title": tr.title,
                "artist": tr.artist,
                "album": tr.album,
                "duration": tr.duration,
                "format": format,
                "source": source,
                "filePath": tr.portable_path,
                "cover": cover,
                "coverSource": cover_source,
            })
            .to_string();
            return ActiveListeningSession {
                bookmark_key: self.bookmarks.listening_key(entry),
                bookmark_live: false,
                entry_id: entry.entry_id.clone(),
                track_id: entry.track_id.clone(),
                stat_key,
                title: tr.title.clone(),
                artist: tr.artist.clone(),
                cover,
                cover_source,
                source,
                snapshot_json: Some(snapshot_json),
                duration_sec: tr.duration.max(0.0),
                last_position_sec: 0.0,
                accumulated_seconds: 0.0,
                total_played_seconds: 0.0,
                last_playing_at_ms: is_playing.then_some(now_ms),
                ever_played: is_playing,
                play_counted: false,
            };
        }

        let snap_val = entry
            .snapshot_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
        let snap_str = |k: &str| -> String {
            snap_val
                .as_ref()
                .and_then(|v| v.get(k))
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_string()
        };
        let title = snap_str("title");
        let artist = snap_str("artist");
        let source = {
            let s = snap_str("source");
            if s.is_empty() {
                resolve_entry_source(entry)
            } else {
                s
            }
        };
        let cover = snap_val
            .as_ref()
            .and_then(|v| v.get("cover"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let cover_source = snap_val
            .as_ref()
            .and_then(|v| v.get("coverSource").or_else(|| v.get("cover_source")))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let stat_key = get_logical_track_key(&entry.track_id, &title, &artist);
        ActiveListeningSession {
            bookmark_key: self.bookmarks.listening_key(entry),
            bookmark_live: playback_ab_loop::is_live_stream_entry(entry, entry_duration_seconds(entry)),
            entry_id: entry.entry_id.clone(),
            track_id: entry.track_id.clone(),
            stat_key,
            title,
            artist,
            cover,
            cover_source,
            source,
            snapshot_json: entry.snapshot_json.clone(),
            duration_sec: entry_duration_seconds(entry).max(0.0),
            last_position_sec: 0.0,
            accumulated_seconds: 0.0,
            total_played_seconds: 0.0,
            last_playing_at_ms: is_playing.then_some(now_ms),
            ever_played: is_playing,
            play_counted: false,
        }
    }

    fn live_clock_position_snapshot(&self, now_ms: i64) -> (String, f64, f64) {
        let clock = self.clock.lock();
        let snap = clock.snapshot();
        (snap.track_id.clone(), clock.position_at(now_ms), snap.duration)
    }

    fn apply_clock_position(
        session: &mut ActiveListeningSession,
        clock_track_id: &str,
        live_pos: f64,
        clock_dur: f64,
    ) {
        if clock_track_id == session.track_id {
            if live_pos.is_finite() && live_pos > session.last_position_sec {
                session.last_position_sec = live_pos;
            }
            if session.duration_sec <= 0.0 && clock_dur.is_finite() && clock_dur > 0.0 {
                session.duration_sec = clock_dur;
            }
        }
    }

    fn start_listening_session(&self, entry: &QueueEntryView, now_ms: i64, is_playing: bool) {
        let session = self.build_listening_session(entry, now_ms, is_playing);
        *self.listening_tracker.lock() = Some(session);
    }

    fn resume_listening_session(&self, entry: &QueueEntryView, now_ms: i64) {
        let mut guard = self.listening_tracker.lock();
        if let Some(session) = guard.as_mut()
            && session.entry_id == entry.entry_id
        {
            if let Some(prev_ms) = session.last_playing_at_ms
                && now_ms > prev_ms
            {
                let delta = ((now_ms - prev_ms) as f64 / 1000.0).min(10.0);
                session.accumulated_seconds += delta;
                session.total_played_seconds += delta;
            }
            session.last_playing_at_ms = Some(now_ms);
            session.ever_played = true;
            return;
        }
        *guard = Some(self.build_listening_session(entry, now_ms, true));
    }

    fn pause_listening_session(&self, now_ms: i64) {
        let (clock_track_id, live_pos, clock_dur) = self.live_clock_position_snapshot(now_ms);
        let boundary = self.listening_tracker.lock().as_ref().filter(|s| s.last_playing_at_ms.is_some()).map(|s| (
            s.bookmark_key.clone(), s.track_id.clone(), s.bookmark_live, s.last_position_sec, s.duration_sec));
        if let Some((key,id,live,last,duration)) = boundary {
            let same = clock_track_id == id;
            let _ = self.bookmarks.save_resume_key(&key, &id, if same {live_pos} else {last}, if same && clock_dur > 0. {clock_dur} else {duration}, live, now_ms);
        }
        let payload = {
            let mut guard = self.listening_tracker.lock();
            let Some(session) = guard.as_mut() else {
                return;
            };
            Self::apply_clock_position(session, &clock_track_id, live_pos, clock_dur);
            if let Some(prev) = session.last_playing_at_ms.take() {
                let delta = ((now_ms - prev).max(0) as f64 / 1000.0).min(10.0);
                session.accumulated_seconds += delta;
                session.total_played_seconds += delta;
            }
            if session.accumulated_seconds >= 0.5 && !session.stat_key.trim().is_empty() {
                let delta_plays = if !session.play_counted && session.total_played_seconds >= 5.0 {
                    session.play_counted = true;
                    1
                } else {
                    0
                };
                let delta_seconds = std::mem::take(&mut session.accumulated_seconds);
                Some((
                    ListeningEventInput {
                        stat_key: session.stat_key.clone(),
                        title: session.title.clone(),
                        artist: session.artist.clone(),
                        day_key: None,
                        delta_seconds,
                        delta_plays,
                        delta_skips: 0,
                        delta_completions: 0,
                        played_at_ms: Some(now_ms),
                        cover: session.cover.clone(),
                        cover_source: session.cover_source.clone(),
                    },
                    session.source.clone(),
                    session.track_id.clone(),
                    session.snapshot_json.clone(),
                ))
            } else {
                None
            }
        };
        if let Some((event, source, track_id, snap)) = payload {
            let _ = ListeningStatsService::new(self.db.clone()).record_playback_event(
                &event,
                &source,
                &track_id,
                snap.as_deref(),
            );
        }
    }

    fn flush_listening_progress(&self, now_ms: i64) {
        let clock_snap = self.clock.lock().snapshot().clone();
        if clock_snap.state != PlaybackTransportState::Playing {
            if let Some(session) = self.listening_tracker.lock().as_mut() {
                session.last_playing_at_ms = None;
            }
            return;
        }
        let current = self
            .maintainer
            .lock()
            .as_ref()
            .and_then(|m| m.current_window().and_then(|w| w.current.clone()));
        let payload = {
            let mut guard = self.listening_tracker.lock();
            if let Some(ref cur) = current
                && guard.as_ref().is_none_or(|s| s.entry_id != cur.entry_id)
            {
                *guard = Some(self.build_listening_session(cur, now_ms, true));
            }
            let Some(session) = guard.as_mut() else {
                return;
            };
            if let Some(prev) = session.last_playing_at_ms {
                let delta = ((now_ms - prev).max(0) as f64 / 1000.0).min(10.0);
                session.accumulated_seconds += delta;
                session.total_played_seconds += delta;
            }
            session.last_playing_at_ms = Some(now_ms);
            session.ever_played = true;
            session.last_position_sec = clock_snap.position.max(0.0);
            if session.duration_sec <= 0.0 && clock_snap.duration > 0.0 {
                session.duration_sec = clock_snap.duration;
            }
            if (session.accumulated_seconds >= 5.0
                || (!session.play_counted
                    && session.total_played_seconds >= 5.0
                    && session.accumulated_seconds >= 0.5))
                && !session.stat_key.trim().is_empty()
            {
                let delta_plays = if !session.play_counted {
                    session.play_counted = true;
                    1
                } else {
                    0
                };
                let delta_seconds = std::mem::take(&mut session.accumulated_seconds);
                Some((
                    ListeningEventInput {
                        stat_key: session.stat_key.clone(),
                        title: session.title.clone(),
                        artist: session.artist.clone(),
                        day_key: None,
                        delta_seconds,
                        delta_plays,
                        delta_skips: 0,
                        delta_completions: 0,
                        played_at_ms: Some(now_ms),
                        cover: session.cover.clone(),
                        cover_source: session.cover_source.clone(),
                    },
                    session.source.clone(),
                    session.track_id.clone(),
                    session.snapshot_json.clone(),
                ))
            } else {
                None
            }
        };
        if let Some((event, source, track_id, snap)) = payload {
            let _ = ListeningStatsService::new(self.db.clone()).record_playback_event(
                &event,
                &source,
                &track_id,
                snap.as_deref(),
            );
        }
    }

    fn finish_listening_session(&self, now_ms: i64, natural_end: bool) {
        let (clock_track_id, live_pos, clock_dur) = self.live_clock_position_snapshot(now_ms);
        let Some(mut session) = self.listening_tracker.lock().take() else {
            return;
        };
        if session.ever_played && let Some(observer) = self.podcast_progress.get() {
            let same = clock_track_id == session.track_id;
            observer.finish(&session.track_id, &session.entry_id, session.snapshot_json.as_deref(),
                if same { live_pos } else { session.last_position_sec },
                if same && clock_dur > 0. { clock_dur } else { session.duration_sec }, natural_end, now_ms);
        }
        if !natural_end {
            let same = clock_track_id == session.track_id;
            let _ = self.bookmarks.save_resume_key(&session.bookmark_key, &session.track_id,
                if same {live_pos} else {session.last_position_sec}, if same && clock_dur > 0. {clock_dur} else {session.duration_sec}, session.bookmark_live, now_ms);
        }
        Self::apply_clock_position(&mut session, &clock_track_id, live_pos, clock_dur);
        if let Some(prev) = session.last_playing_at_ms.take() {
            let delta = ((now_ms - prev).max(0) as f64 / 1000.0).min(10.0);
            session.accumulated_seconds += delta;
            session.total_played_seconds += delta;
        }
        if !session.ever_played || session.stat_key.trim().is_empty() {
            return;
        }
        let ratio = if natural_end {
            1.0
        } else if session.duration_sec > 0.0 {
            session.last_position_sec / session.duration_sec
        } else {
            0.0
        };
        let delta_completions = if session.duration_sec > 0.0
            && (natural_end
                || (ratio >= 0.9 && session.total_played_seconds >= session.duration_sec * 0.5))
        {
            1
        } else {
            0
        };
        let delta_skips = if session.duration_sec > 0.0 && ratio < 0.5 && !natural_end {
            1
        } else {
            0
        };
        let delta_seconds = if session.accumulated_seconds >= 0.5 {
            session.accumulated_seconds
        } else {
            0.0
        };
        let delta_plays =
            if !session.play_counted && (delta_completions > 0 || session.total_played_seconds >= 5.0)
            {
                1
            } else {
                0
            };
        if delta_seconds > 0.0 || delta_plays > 0 || delta_skips > 0 || delta_completions > 0 {
            let _ = ListeningStatsService::new(self.db.clone()).record_playback_event(
                &ListeningEventInput {
                    stat_key: session.stat_key,
                    title: session.title,
                    artist: session.artist,
                    day_key: None,
                    delta_seconds,
                    delta_plays,
                    delta_skips,
                    delta_completions,
                    played_at_ms: Some(now_ms),
                    cover: session.cover,
                    cover_source: session.cover_source,
                },
                &session.source,
                &session.track_id,
                session.snapshot_json.as_deref(),
            );
        }
    }

    pub(crate) fn flush_resume_bookmark(&self) -> CoreResult<()> {
        let _transport = self.transport_serial.lock();
        let now = now_epoch_ms();
        let (entry, duration, live) = self.current_entry_with_duration();
        let Some(entry) = entry else { return Ok(()) };
        let clock = self.clock.lock();
        if clock.snapshot().state == PlaybackTransportState::Ended || clock.snapshot().track_id != entry.track_id {return Ok(())}
        let position = clock.position_at(now);
        drop(clock);
        self.bookmarks.save_resume_entry(&entry, position, duration, live, now)
    }

    pub(crate) fn capture_podcast_progress(&self, closing: bool) {
        let _transport = self.transport_serial.lock();
        let Some(observer) = self.podcast_progress.get() else { return };
        let now = now_epoch_ms();
        let state = self.snapshot();
        let mut clock = state.clock;
        if !self.is_managed_cast() {
            clock.position = self.clock.lock().position_at(now);
        }
        observer.observe(state.window.as_ref().and_then(|w| w.current.as_ref()), &clock, now);
        observer.capture(now, closing);
    }

    fn state_with_window(&self, window: Option<QueuePlaybackWindow>) -> PlaybackCoordinatorState {
        self.project_state(window, None)
    }

    fn project_state(
        &self,
        window: Option<QueuePlaybackWindow>,
        mut stream_title: Option<String>,
    ) -> PlaybackCoordinatorState {
        let clock=self.cast_projection(&window);
        if let Some(observer) = self.podcast_progress.get() {
            observer.observe(window.as_ref().and_then(|w| w.current.as_ref()), &clock, now_epoch_ms());
        }
        {
            let titles = self.stream_title.lock();
            let title = active_stream_title(&window, &titles);
            if stream_title.as_deref() != title {
                stream_title = title.map(str::to_owned);
            }
        }
        PlaybackCoordinatorState {
            window,
            play_mode: *self.play_mode.read(),
            clock,
            volume: *self.volume.read(),
            sleep_fade_gain: *self.sleep_fade_gain.read(),
            sleep_timer: self.sleep_timer.lock().state().cloned(),
            stream_title,
        }
    }
}

impl Drop for PlaybackCoordinator {
    fn drop(&mut self) {
        self.stop_loudnorm_observer();
        self.stop_bpm_observer();
    }
}

pub(crate) fn to_queue_play_mode(mode: PlaybackOrderMode) -> QueuePlayMode {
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
        // SQL owns the full ordering. Looping a two-slot native window repeats stale tracks.
        PlaybackOrderMode::Sequential
        | PlaybackOrderMode::Heart
        | PlaybackOrderMode::ListLoop
        | PlaybackOrderMode::Shuffle => "sequential",
    }
}

/// Metadata duration, in seconds, for a queued recording before the decoder reports its length.
pub fn entry_duration_seconds(entry: &QueueEntryView) -> f64 {
    if let Some(ref tr) = entry.track {
        return if tr.duration.is_finite() && tr.duration >= 0.0 {
            tr.duration
        } else {
            0.0
        };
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
    if let Some(s)=crate::hub::provider_audio::source(entry){return s;}
    if let Some(ref tr) = entry.track
        && !tr.portable_path.is_empty()
    {
        return tr.portable_path.clone();
    }
    if let Some(ref raw_snap) = entry.snapshot_json
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_snap)
    {
        for key in ["streamUrl", "url", "filePath", "portablePath"] {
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
    if let Some(raw) = entry.snapshot_json.as_deref()
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(raw)
        && let Some(source) = value["source"]
            .as_str()
            .filter(|s| s.contains('/') || s.contains('\\') || s.contains(':'))
    {
        // Legacy native snapshots use `source` for a URI; TrackData uses it for a provider ID.
        return source.to_owned();
    }
    entry.track_id.clone()
}

#[derive(Default)]
struct HydratedQueueExt {
    replay_gain: Option<TaeReplayGainTags>,
    sacd_source: Option<String>,
    sub_track: Option<String>,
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

#[cfg(test)]
thread_local! {
    static QUEUE_EXT_QUERIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn load_queue_ext(db: &TwilightDb, entry: &QueueEntryView) -> (HydratedQueueExt, bool) {
    let mut ext = HydratedQueueExt::default();
    let mut rg = TaeReplayGainTags::default();
    let mut has_rg = false;

    let track_id = &entry.track_id;
    let file_key = entry.track.as_ref().map(|t| t.file_key.as_str());
    let snapshot_only = entry
        .snapshot_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .is_some_and(|value| value["playlistSourceSnapshot"] == true);

    let rows = db.read(|conn| {
        let te: Option<(Option<String>, Option<String>)> = if snapshot_only {
            None
        } else {
            #[cfg(test)]
            QUEUE_EXT_QUERIES.set(QUEUE_EXT_QUERIES.get() + 1);
            conn.prepare_cached(
                "SELECT replaygain_json, source_payload_json FROM track_ext WHERE track_id = ?1",
            )?.query_row(
                params![track_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        };

        let pf: Option<(Option<f64>, Option<f64>, Option<f64>)> = if let Some(fk) = file_key {
            #[cfg(test)]
            QUEUE_EXT_QUERIES.set(QUEUE_EXT_QUERIES.get() + 1);
            conn.prepare_cached(
                "SELECT replaygain_track_db, replaygain_album_db, lufs_integrated FROM physical_files WHERE file_key = ?1",
            )?.query_row(
                params![fk],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
        } else {
            None
        };
        let (replay_gain, source) = te.unwrap_or_default();
        Ok((replay_gain, source, pf))
    });
    let hydrated = rows.is_ok();
    if let Ok((rg_json, src_json, pf_rg)) = rows {
        if let Some(raw_rg) = rg_json
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_rg)
        {
            parse_replay_gain_from_value(&val, &mut rg, &mut has_rg);
        }
        if let Some(raw_src) = src_json
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_src)
        {
            parse_replay_gain_from_value(&val, &mut rg, &mut has_rg);
            ext.sub_track = val["subTrack"].as_str().map(str::to_owned);
            if let Some(s) = val["sacdSource"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ext.sacd_source = Some(s.to_string());
            }
        }
        if let Some((t_db, a_db, lufs)) = pf_rg {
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
    (ext, hydrated)
}

/// Converts a SQLite [`QueueEntryView`] (hydrating `track_ext` ReplayGain & SACD sub-track URIs)
/// into a native [`TaeQueueItem`] matching `QueueManager.cpp` expectations.
pub fn build_tae_queue_item(db: &TwilightDb, entry: &QueueEntryView) -> TaeQueueItem {
    build_tae_queue_item_from_ext(entry, load_queue_ext(db, entry).0)
}

fn build_tae_queue_item_from_ext(entry: &QueueEntryView, mut ext: HydratedQueueExt) -> TaeQueueItem {
    let base_source = resolve_entry_source(entry);
    let granted=base_source.starts_with("twilight-provider://audio/");
    if granted{ext.sacd_source=None;ext.sub_track=None;}
    match entry.track.as_ref() {
        Some(tr) => {
            // Existing explicit SACD URIs already contain area/track routing.
            let sub_track = if ext.sacd_source.is_none() && tr.sacd_iso_track.is_none() {
                ext.sub_track
            } else {
                None
            };
            let source = if let Some(sacd_uri) = ext.sacd_source {
                sacd_uri
            } else if let Some(n) = tr.sacd_iso_track
                && !granted && !base_source.contains("?area=")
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
                queue_entry_id:Some(entry.entry_id.clone()),
                id: entry.entry_id.clone(),
                logical_queue_end: None,
                source,
                title: Some(tr.title.clone()),
                artist: Some(tr.artist.clone()),
                album: Some(tr.album.clone()),
                duration_ms: Some((tr.duration.max(0.0) * 1_000.0).round() as u64),
                duration_seconds: Some(tr.duration),
                cue_range: None,
                cue_start_seconds,
                cue_end_seconds,
                cue_virtual_pregap_seconds: None,
                sub_track,
                measured_integrated_lufs:None,measured_true_peak_db:None,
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
            let cue_start_seconds = snap_val
                .as_ref()
                .and_then(|v| {
                    v["cueRange"]["startSeconds"]
                        .as_f64()
                        .or_else(|| v["cueStartSec"].as_f64())
                })
                .filter(|v| v.is_finite() && *v >= 0.);
            let cue_end_seconds = snap_val
                .as_ref()
                .and_then(|v| {
                    v["cueRange"]["endSeconds"]
                        .as_f64()
                        .or_else(|| v["cueEndSec"].as_f64())
                })
                .filter(|v| v.is_finite() && cue_start_seconds.is_some_and(|s| *v > s));
            TaeQueueItem {
                queue_entry_id:Some(entry.entry_id.clone()),
                id: entry.entry_id.clone(),
                source: ext.sacd_source.unwrap_or(base_source),
                title: snap_str("title"),
                artist: snap_str("artist"),
                album: snap_str("album"),
                duration_ms: (dur_sec > 0.0).then_some((dur_sec * 1_000.0).round() as u64),
                duration_seconds: (dur_sec > 0.0).then_some(dur_sec),
                cue_start_seconds,
                cue_end_seconds,
                sub_track: snap_str("subTrack"),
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

#[path="output_edit.rs"]
mod output_edit;
#[path="audio_recovery.rs"]
mod audio_recovery;
pub use audio_recovery::{AudioRecoveryKind,AudioRecoveryPhase,AudioRecoveryState};
#[path="output_profiles.rs"] pub mod output_profiles;
pub use output_edit::{OutputChoices,OutputChange};
#[path="output_parameters.rs"]
mod output_parameters;
pub use output_parameters::UpmixParameter;
pub(crate) use output_parameters::normalize_advanced_output;
pub(crate) fn profile_local_output(s:&AppSettings)->CoreResult<OutputConfig>{output_edit::native_config(s,None,None)}

#[cfg(test)]
mod listening_stats_tests {
    use super::*;
    use twilight_db::library::{TrackInput, upsert_tracks};

    #[test]
    fn native_lookahead_reuses_hydration_and_refreshes_after_external_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite");
        let db = TwilightDb::open(&path).unwrap();
        let external = TwilightDb::open(&path).unwrap();
        let tracks = ["first", "next"].map(|id| TrackInput {
            id: id.into(),
            title: id.into(),
            source: "local".into(),
            file_key: id.into(),
            file_path: dir
                .path()
                .join(format!("{id}.flac"))
                .to_string_lossy()
                .into_owned(),
            duration: 100.0,
            ..Default::default()
        });
        let files = tracks.each_ref().map(|track| twilight_db::PhysicalFileInput {
            file_key: track.file_key.clone(),
            abs_path: track.file_path.clone(),
            ..Default::default()
        });
        twilight_db::library::upsert_physical_files(&db, &files).unwrap();
        upsert_tracks(&db, &tracks).unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let coord =
            PlaybackCoordinator::new(db, None, persistence, &AppSettings::default()).unwrap();
        let entries = tracks.map(|track| QueueInsertItem {
            track_id: track.id,
            snapshot_json: None,
        });
        let win = coord
            .load_tracks(&entries, 0, PlaybackOrderMode::Sequential, "test", false)
            .unwrap()
            .window
            .unwrap();
        let current = win.current.as_ref().unwrap();
        let next = win.next.as_ref().unwrap();

        QUEUE_EXT_QUERIES.set(0);
        for _ in 0..20 {
            build_tae_queue_item(&coord.db, current);
            build_tae_queue_item(&coord.db, next);
        }
        let uncached = QUEUE_EXT_QUERIES.replace(0);
        assert_eq!(uncached, 80);
        let mut cache = NativeBaseItems::default();
        let first = coord.native_items(&win, PlaybackOrderMode::Sequential, &mut cache);
        assert_eq!(QUEUE_EXT_QUERIES.replace(0), 4);
        for _ in 0..20 {
            assert_eq!(
                coord.native_items(&win, PlaybackOrderMode::Sequential, &mut cache),
                first
            );
        }
        let cached = QUEUE_EXT_QUERIES.replace(0);
        assert_eq!(cached, 0);
        eprintln!("20 stable refreshes: {uncached} -> {cached} supplemental metadata queries");

        external.write(|tx| {
            assert_eq!(tx.execute(
                "UPDATE physical_files SET replaygain_track_db = -3 WHERE file_key = ?1",
                [&current.track.as_ref().unwrap().file_key],
            )?, 1);
            tx.execute(
                "INSERT INTO track_ext (track_id, replaygain_json) VALUES (?1, '{\"trackGainDb\":-6}')
                 ON CONFLICT(track_id) DO UPDATE SET replaygain_json = excluded.replaygain_json",
                [&next.track_id],
            )?;
            Ok(())
        }).unwrap();
        let updated = coord.native_items(&win, PlaybackOrderMode::Sequential, &mut cache);
        assert_eq!(updated[0].replay_gain_track_db, Some(-3.0));
        assert_eq!(updated[1].replay_gain_track_db, Some(-6.0));
        assert_eq!(QUEUE_EXT_QUERIES.replace(0), 4);
        assert_eq!(updated[0].logical_queue_end, Some(false));
        assert_eq!(updated[1].logical_queue_end, Some(true));

        // Queue semantics update independently of the hydrated metadata.
        let mut terminal = win.clone();
        terminal.queue.total = 1;
        terminal.next = None;
        let items = coord.native_items(&terminal, PlaybackOrderMode::Sequential, &mut cache);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].logical_queue_end, Some(true));
        let items = coord.native_items(&terminal, PlaybackOrderMode::Repeat, &mut cache);
        assert_eq!(items[0].logical_queue_end, Some(false));
        assert_eq!(QUEUE_EXT_QUERIES.replace(0), 0);
    }

    fn make_coordinator(dir: &Path) -> (TwilightDb, PlaybackCoordinator) {
        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[
                TrackInput {
                    id: "trk-1".into(),
                    title: "Track One".into(),
                    artist: "Artist One".into(),
                    album: "Album One".into(),
                    codec: "flac".into(),
                    duration: 100.0,
                    source: "local".into(),
                    file_path: "D:/music/1.flac".into(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-2".into(),
                    title: "Track Two".into(),
                    artist: "Artist Two".into(),
                    album: "Album One".into(),
                    codec: "mp3".into(),
                    duration: 100.0,
                    source: "local".into(),
                    file_path: "D:/music/2.mp3".into(),
                    ..Default::default()
                },
            ],
        )
        .unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.join("playback-session.json"),
            dir.join("queue-workspace.json"),
        );
        let settings = AppSettings::default();
        let coord = PlaybackCoordinator::new(db.clone(), None, persistence, &settings).unwrap();
        (db, coord)
    }

    #[test]
    fn shared_snapshot_reuses_both_slots_but_samples_every_clock_tick() {
        let dir = tempfile::tempdir().unwrap();
        let (_, coord) = make_coordinator(dir.path());
        assert!(coord.try_shared_snapshot().unwrap().window.is_none());
        let items = ["trk-1", "trk-2"].map(|id| QueueInsertItem {
            track_id: id.into(),
            snapshot_json: None,
        });
        let loaded = coord.load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true).unwrap();
        let pointers = |s: &PlaybackCoordinatorState| {
            let w = s.window.as_ref().unwrap();
            [&w.current, &w.next].map(|entry| {
                entry.as_ref().unwrap().track.as_ref().unwrap().title.as_ptr()
            })
        };
        let original = pointers(&coord.try_shared_snapshot().unwrap());
        for step in 1..=20 {
            let at = loaded.clock.sampled_at_ms + step * 50;
            let tick = coord.tick_shared(at).unwrap();
            assert_eq!(pointers(&tick), original);
            assert_eq!(tick.clock.sampled_at_ms, at);
            assert!((tick.clock.position - step as f64 * 0.05).abs() < 1e-6);
            drop(tick);
            let view = coord.try_shared_snapshot().unwrap();
            assert_eq!(pointers(&view), original);
            assert_eq!(view.clock, coord.try_snapshot().unwrap().clock);
        }

        let retained = coord.try_shared_snapshot().unwrap();
        assert!(Arc::ptr_eq(&retained, &coord.try_shared_snapshot().unwrap()));
        coord.set_volume(0.35).unwrap();
        assert_eq!(coord.try_shared_snapshot().unwrap().volume, 0.35);
        let seek = coord.seek(30.).unwrap();
        let after = coord.try_shared_snapshot().unwrap();
        assert_eq!(after.clock, seek.clock);
        assert_eq!(after.volume, 0.35);
        assert!((retained.clock.position - 1.).abs() < 1e-6);
        assert_ne!(retained.clock.epoch, after.clock.epoch);
    }

    #[test]
    fn shared_snapshot_follows_rehydration_duplicate_occurrences_and_cast() {
        let dir = tempfile::tempdir().unwrap();
        let (db, coord) = make_coordinator(dir.path());
        let items = ["trk-1", "trk-1"].map(|id| QueueInsertItem {
            track_id: id.into(),
            snapshot_json: None,
        });
        let loaded = coord.load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", false).unwrap();
        let window = loaded.window.unwrap();
        let first = window.current.unwrap().entry_id;
        let second = window.next.unwrap().entry_id;
        *coord.stream_title.lock() = Some((first.clone(), "First".into()));
        assert_eq!(coord.try_shared_snapshot().unwrap().stream_title.as_deref(), Some("First"));
        *coord.stream_title.lock() = Some((first.clone(), "Updated".into()));
        assert_eq!(coord.try_shared_snapshot().unwrap().stream_title.as_deref(), Some("Updated"));

        db.write(|tx| {
            assert_eq!(tx.execute("UPDATE tracks SET title='Edited' WHERE id='trk-1'", [])?, 1);
            Ok(())
        }).unwrap();
        coord.maintainer.lock().as_mut().unwrap().rebind_window(&db).unwrap();
        {
            let refreshed = coord.try_shared_snapshot().unwrap();
            let w = refreshed.window.as_ref().unwrap();
            assert_eq!(w.queue.revision, window.queue.revision);
            assert_eq!(w.current.as_ref().unwrap().entry_id, first);
            for entry in [&w.current, &w.next] {
                assert_eq!(entry.as_ref().unwrap().track.as_ref().unwrap().title, "Edited");
            }
        }
        coord.next(false).unwrap();
        let advanced = coord.try_shared_snapshot().unwrap();
        assert_eq!(advanced.window.as_ref().unwrap().current.as_ref().unwrap().entry_id, second);
        assert!(advanced.stream_title.is_none());
        drop(advanced);

        coord.cast_claim(&first);
        assert_eq!(coord.try_shared_snapshot().unwrap().clock.state, PlaybackTransportState::Loading);
        assert!(coord.accept_cast(&second, &crate::hub::cast_transport::Sample {
            position: 17., duration: 93., state: PlaybackTransportState::Paused, ended: false,
        }));
        let confirmed = coord.try_shared_snapshot().unwrap();
        assert_eq!(confirmed.clock.source, PlaybackSampleSource::Receiver);
        assert_eq!(confirmed.clock.position, 17.);
        assert_eq!(confirmed.clock, coord.snapshot().clock);
        coord.cast_release();
    }

    #[test]
    fn shared_snapshot_stream_kind_tracks_duration_and_new_hydration() {
        let dir = tempfile::tempdir().unwrap();
        let (_, coord) = make_coordinator(dir.path());
        let item = QueueInsertItem {
            track_id: "stream:station".into(),
            snapshot_json: Some(serde_json::json!({"streamUrl":"https://example.invalid/audio"}).to_string()),
        };
        let state = coord.load_tracks(&[item], 0, PlaybackOrderMode::Sequential, "test", false).unwrap();
        let mut window = Arc::new(state.window.unwrap());
        let mut cache = None;
        assert!(NativeStreamKind::is_live(&mut cache, &window, 0.));
        assert!(NativeStreamKind::is_live(&mut cache, &window, 0.));
        assert!(!NativeStreamKind::is_live(&mut cache, &window, 15.));
        Arc::make_mut(&mut window).current.as_mut().unwrap().snapshot_json =
            Some(serde_json::json!({"isLive":true}).to_string());
        assert!(NativeStreamKind::is_live(&mut cache, &window, 15.));
    }

    #[test]
    fn shared_snapshot_skips_in_flight_transport_even_with_a_cached_window() {
        let dir = tempfile::tempdir().unwrap();
        let (_, coord) = make_coordinator(dir.path());
        assert!(coord.try_shared_snapshot().is_some());
        std::thread::scope(|scope| {
            let _transport = coord.transport_serial.lock();
            let read = scope.spawn(|| coord.try_shared_snapshot().is_none());
            assert!(read.join().unwrap());
        });
        assert!(coord.try_shared_snapshot().is_some());
    }

    #[test]
    fn playback_records_plays_seconds_skips_completions_and_respects_restart() {
        let dir = tempfile::tempdir().unwrap();
        let (db, coord) = make_coordinator(dir.path());
        let stats = ListeningStatsService::new(db);

        let items = vec![
            QueueInsertItem {
                track_id: "trk-1".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "trk-2".into(),
                snapshot_json: None,
            },
        ];

        // Load paused and skip immediately -> must NOT record a skip when never played.
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", false)
            .unwrap();
        coord.next(false).unwrap();
        assert!(stats.top_tracks(10).unwrap().is_empty());

        // Start trk-2, simulate 1s heartbeats over >5s playback via clock + tick, then skip before 50%.
        coord.play().unwrap();
        let start_ms = coord.clock.lock().snapshot().sampled_at_ms;
        let epoch = coord.clock.lock().epoch();
        for step in 1..=6 {
            let at_ms = start_ms + step * 1_000;
            coord.clock.lock().ingest(PlaybackClockSample {
                track_id: "trk-2".into(),
                epoch,
                position: step as f64,
                duration: Some(100.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
                sampled_at_ms: at_ms,
                source: PlaybackSampleSource::NativeTimePos,
                expected_rewind: false,
            });
            coord.tick(at_ms).unwrap();
        }
        let rows = stats.top_tracks(10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Track Two");
        assert_eq!(rows[0].plays, 1);
        assert!(rows[0].seconds >= 5.0);

        // Next (<50% of 100s) -> skip recorded on trk-2.
        coord.next(false).unwrap();
        // Wait: wrap=false on sequential at last track keeps trk-2; test previous + natural end on trk-1:
        let after_skip = stats.top_tracks(10).unwrap();
        assert_eq!(after_skip[0].skips, 1);

        // Load trk-1 playing, seek to 5s and call previous() (>3s restart) -> NO skip!
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        coord.seek(10.0).unwrap();
        coord.previous(true).unwrap();
        let trk1_before_end = stats
            .top_tracks(10)
            .unwrap()
            .into_iter()
            .find(|r| r.title == "Track One");
        assert!(trk1_before_end.is_none() || trk1_before_end.unwrap().skips == 0);

        // Natural EOF -> completion + play counted on trk-1.
        coord.on_track_ended().unwrap();
        let trk1 = stats
            .top_tracks(10)
            .unwrap()
            .into_iter()
            .find(|r| r.title == "Track One")
            .unwrap();
        assert_eq!(trk1.completions, 1);
        assert_eq!(trk1.skips, 0);
        assert_eq!(trk1.plays, 1);
    }

    #[test]
    fn short_pause_resume_cycles_count_single_play_and_seek_stop_does_not_complete() {
        let dir = tempfile::tempdir().unwrap();
        let (db, coord) = make_coordinator(dir.path());
        let stats = ListeningStatsService::new(db);

        let items = vec![
            QueueInsertItem {
                track_id: "trk-1".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "trk-2".into(),
                snapshot_json: None,
            },
        ];

        // (a) 4 x 3.1s play/pause cycles across one session on trk-1 must record plays == 1
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        let entry1 = coord.snapshot().window.unwrap().current.unwrap();
        let mut cursor_ms = coord
            .listening_tracker
            .lock()
            .as_ref()
            .and_then(|s| s.last_playing_at_ms)
            .unwrap();
        for cycle in 0..4 {
            cursor_ms += 3_100;
            coord.pause_listening_session(cursor_ms);
            if cycle < 3 {
                cursor_ms += 500;
                coord.resume_listening_session(&entry1, cursor_ms);
            }
        }
        coord.finish_listening_session(cursor_ms, false);

        let rows = stats.top_tracks(10).unwrap();
        let trk1 = rows.iter().find(|r| r.title == "Track One").unwrap();
        assert_eq!(trk1.plays, 1);
        assert!(trk1.seconds >= 12.0);

        // (b) 1s listen + seek(95s) + stop() on 100s track trk-2 must record completions == 0
        coord
            .load_tracks(&items, 1, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        let start_ms = coord
            .listening_tracker
            .lock()
            .as_ref()
            .and_then(|s| s.last_playing_at_ms)
            .unwrap();
        let epoch = coord.clock.lock().epoch();
        let at_1s = start_ms + 1_000;
        coord.clock.lock().ingest(PlaybackClockSample {
            track_id: "trk-2".into(),
            epoch,
            position: 1.0,
            duration: Some(100.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: at_1s,
            source: PlaybackSampleSource::NativeTimePos,
            expected_rewind: false,
        });
        coord.tick(at_1s).unwrap();
        coord.seek(95.0).unwrap();
        coord.stop().unwrap();

        let rows_after = stats.top_tracks(10).unwrap();
        let trk2 = rows_after.iter().find(|r| r.title == "Track Two").unwrap();
        assert_eq!(trk2.completions, 0);
        assert_eq!(trk2.plays, 0);
        assert!(trk2.seconds >= 0.9);
    }

    #[test]
    fn redundant_play_preserves_elapsed_time_and_live_clock_syncs_without_tick() {
        let dir = tempfile::tempdir().unwrap();
        let (db, coord) = make_coordinator(dir.path());
        upsert_tracks(
            &db,
            &[TrackInput {
                id: "trk-short".into(),
                title: "Short Track".into(),
                artist: "Short Artist".into(),
                album: "Album Short".into(),
                codec: "flac".into(),
                duration: 10.0,
                source: "local".into(),
                file_path: "D:/music/short.flac".into(),
                ..Default::default()
            }],
        )
        .unwrap();
        let stats = ListeningStatsService::new(db);

        let items = vec![
            QueueInsertItem {
                track_id: "trk-1".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "trk-2".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "trk-short".into(),
                snapshot_json: None,
            },
        ];

        // (a) 3.5s play -> redundant play() -> 2.5s play -> stop() must record seconds >= 5.5 and plays == 1.
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        {
            let mut guard = coord.listening_tracker.lock();
            guard.as_mut().unwrap().last_playing_at_ms = Some(now_epoch_ms() - 3_500);
        }
        coord.play().unwrap();
        {
            let mut guard = coord.listening_tracker.lock();
            let s = guard.as_mut().unwrap();
            assert!(
                s.total_played_seconds >= 3.4,
                "expected redundant play() to preserve 3.5s delta, got {}",
                s.total_played_seconds
            );
            s.last_playing_at_ms = Some(now_epoch_ms() - 2_500);
        }
        coord.stop().unwrap();

        let rows = stats.top_tracks(10).unwrap();
        let trk1 = rows.iter().find(|r| r.title == "Track One").unwrap();
        assert!(
            trk1.seconds >= 5.5,
            "expected seconds >= 5.5 after redundant play(), got {}",
            trk1.seconds
        );
        assert_eq!(trk1.plays, 1);

        // (b) Near-end live-clock position sync on stop() without any intermediate tick().
        coord
            .load_tracks(&items, 2, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        {
            let mut guard = coord.listening_tracker.lock();
            let s = guard.as_mut().unwrap();
            s.total_played_seconds = 6.0;
            s.accumulated_seconds = 6.0;
            s.last_position_sec = 0.0;
        }
        let now = now_epoch_ms();
        let epoch = {
            let mut clock = coord.clock.lock();
            clock.begin(
                PlaybackClockTransition {
                    track_id: "trk-short".into(),
                    position: 0.0,
                    duration: Some(10.0),
                    rate: Some(1.0),
                    state: Some(PlaybackTransportState::Playing),
                },
                now - 8_600,
            );
            clock.epoch()
        };
        let ingest = coord.clock.lock().ingest(PlaybackClockSample {
            track_id: "trk-short".into(),
            epoch,
            position: 8.6,
            duration: Some(10.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: now - 600,
            source: PlaybackSampleSource::NativeTimePos,
            expected_rewind: false,
        });
        assert!(ingest.accepted, "expected live clock sample to be accepted");
        // No coord.tick() before stop(): finish_listening_session must sync from live clock (~9.2s / 10.0s >= 0.9).
        coord.stop().unwrap();

        let rows_short = stats.top_tracks(10).unwrap();
        let trk_short = rows_short.iter().find(|r| r.title == "Short Track").unwrap();
        assert_eq!(trk_short.completions, 1);
        assert_eq!(trk_short.skips, 0);
        assert_eq!(trk_short.plays, 1);

        // (c) pause() also syncs live-clock position without an intermediate tick() so subsequent stop() avoids false skip.
        coord
            .load_tracks(&items, 1, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        let now2 = now_epoch_ms();
        let epoch2 = {
            let mut clock = coord.clock.lock();
            clock.begin(
                PlaybackClockTransition {
                    track_id: "trk-2".into(),
                    position: 0.0,
                    duration: Some(100.0),
                    rate: Some(1.0),
                    state: Some(PlaybackTransportState::Playing),
                },
                now2 - 60_500,
            );
            clock.epoch()
        };
        let ingest2 = coord.clock.lock().ingest(PlaybackClockSample {
            track_id: "trk-2".into(),
            epoch: epoch2,
            position: 60.0,
            duration: Some(100.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: now2 - 500,
            source: PlaybackSampleSource::NativeTimePos,
            expected_rewind: false,
        });
        assert!(ingest2.accepted, "expected second live clock sample to be accepted");
        coord.pause().unwrap();
        {
            let guard = coord.listening_tracker.lock();
            let pos = guard.as_ref().unwrap().last_position_sec;
            assert!(
                pos >= 60.0,
                "expected pause() to sync live clock position >= 60.0, got {pos}"
            );
        }
        coord.stop().unwrap();
        let rows_final = stats.top_tracks(10).unwrap();
        let trk2 = rows_final.iter().find(|r| r.title == "Track Two");
        assert!(trk2.is_none() || trk2.unwrap().skips == 0);
    }
}

#[cfg(test)]
mod automix_and_host_recovery_tests {
    use super::*;
    use super::audio_recovery::AudioRecoveryKind;
    use crate::settings::SettingsStore;
    use twilight_db::library::{TrackInput, upsert_tracks};

    fn write_test_wav(path: &Path) {
        let rate = 48_000u32;
        let bytes = rate * 4 * 4;
        let mut wav = b"RIFF".to_vec();
        wav.extend((bytes + 36).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 4).to_le_bytes());
        wav.extend(4u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        wav.resize(bytes as usize + 44, 0);
        std::fs::write(path, wav).unwrap();
    }

    #[test]
    fn automix_observer_snapshot_surfaces_overlay_and_waiting_without_masking() {
        let dir = tempfile::tempdir().unwrap();
        let session_path = dir.path().join("playback-session.json");
        let mut settings = AppSettings::default();
        settings.auto_mix_mode = AutoMixMode::SmartTransition;

        let observer = playback_automix::Observer::new(&session_path, &settings);

        // 1. Native "degraded" with empty reason & no overlay (no next track yet) -> waiting token.
        let mut info = PlaybackInfo {
            auto_mix_mode: "natural".into(),
            auto_mix_state: "degraded".into(),
            auto_mix_reason: String::new(),
            ..Default::default()
        };
        observer.sync_native_info(&info);
        let snap = observer.snapshot(&settings, None);
        assert_eq!(snap.phase, "degraded");
        assert_eq!(snap.reason, "new_preparation");

        // 2. Stages 1-4 ("preparing") must NOT be masked even when native still reports "off" or "degraded".
        *observer.overlay_state.write() = Some(("preparing".into(), "retrying".into()));
        info.auto_mix_state = "off".into();
        observer.sync_native_info(&info);
        let snap_off = observer.snapshot(&settings, Some(&info));
        assert_eq!(snap_off.phase, "preparing");
        assert_eq!(snap_off.reason, "retrying");

        info.auto_mix_state = "degraded".into();
        let snap_deg = observer.snapshot(&settings, Some(&info));
        assert_eq!(snap_deg.phase, "preparing");
        assert_eq!(snap_deg.reason, "retrying");

        // 3. Pre-prepare failure in overlay must not be masked by native "off".
        *observer.overlay_state.write() =
            Some(("degraded".into(), "low_beat_confidence".into()));
        info.auto_mix_state = "off".into();
        let snap_err = observer.snapshot(&settings, Some(&info));
        assert_eq!(snap_err.phase, "degraded");
        assert_eq!(snap_err.reason, "low_beat_confidence");

        // 4. Mode Off always projects "off" cleanly.
        settings.auto_mix_mode = AutoMixMode::Off;
        let snap_disabled = observer.snapshot(&settings, Some(&info));
        assert_eq!(snap_disabled.phase, "off");
        assert!(snap_disabled.reason.is_empty());
    }

    #[test]
    fn automix_observer_apply_settings_and_invalidation_clear_cache_and_active_plan() {
        let dir = tempfile::tempdir().unwrap();
        let session_path = dir.path().join("playback-session.json");
        let cache_dir = dir.path().join("automix-stems-v2");
        std::fs::create_dir_all(&cache_dir).unwrap();
        std::fs::write(cache_dir.join("entry.npy"), vec![7u8; 64]).unwrap();

        let mut settings = AppSettings::default();
        settings.auto_mix_mode = AutoMixMode::SmartTransition;
        settings.auto_mix_stem_cache_mib = 512;
        let observer = playback_automix::Observer::new(&session_path, &settings);

        assert!(observer.snapshot(&settings, None).stem_cache_bytes >= 64);

        // Changing mode invalidates active overlay/signature.
        *observer.active_signature.lock() = Some("sig-1".into());
        settings.auto_mix_mode = AutoMixMode::AiDJ;
        observer.apply_settings(&settings, None);
        assert!(observer.active_signature.lock().is_none());
        let snap = observer.snapshot(&settings, None);
        assert_eq!(snap.phase, "degraded");
        assert_eq!(snap.reason, "mode_changed");

        // Setting cache MiB to 0 clears cached stem files.
        settings.auto_mix_stem_cache_mib = 0;
        observer.apply_settings(&settings, None);
        assert_eq!(observer.snapshot(&settings, None).stem_cache_bytes, 0);
    }

    #[test]
    fn poll_native_throttles_sync_hotplug_on_cadence_and_diagnostic_drift() {
        let dir = tempfile::tempdir().unwrap();
        let db = TwilightDb::open_in_memory().unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let mut settings = AppSettings::default();
        settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        settings.audio_device = "auto".into();

        let engine = Arc::new(Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(engine);
        let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();
        assert!(coord.native_window.lock().is_none());

        // First poll runs immediately even while stopped (`native_window` is None).
        coord.poll_native(1_000).unwrap();
        assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(1_000));

        // Within 1000ms for "auto" device with unchanged diagnostics -> throttled.
        coord.poll_native(1_500).unwrap();
        assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(1_000));

        // At +1000ms -> polls again.
        coord.poll_native(2_000).unwrap();
        assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(2_000));

        // Diagnostic signature change forces immediate poll even before 1000ms elapsed.
        let mut info = coord
            .native()
            .unwrap()
            .engine
            .playback_info()
            .unwrap();
        info.diagnostics.driver_xrun_count += 1;
        coord.poll_hotplug_if_due(coord.native().unwrap(), &info, 2_100);
        assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(2_100));

        // Explicit device uses 5000ms cadence.
        let mut explicit_cfg = coord.native().unwrap().router.committed_config();
        explicit_cfg.device_id = "48000/2".into();
        explicit_cfg.follow_default_device = false;
        coord
            .native()
            .unwrap()
            .router
            .apply_output_config(explicit_cfg)
            .unwrap();
        coord.poll_hotplug_if_due(coord.native().unwrap(), &info, 4_500);
        assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(2_100));
        coord.poll_hotplug_if_due(coord.native().unwrap(), &info, 7_100);
        assert_eq!(coord.hotplug.lock().last_poll_at_ms, Some(7_100));
    }

    #[test]
    fn poll_native_handles_engine_generation_drift_and_host_crash_into_paused() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("tone.wav");
        write_test_wav(&wav);

        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[TrackInput {
                id: "trk-wav".into(),
                title: "Tone".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 4.0,
                source: "local".into(),
                file_path: wav.to_string_lossy().into_owned(),
                ..Default::default()
            }],
        )
        .unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let settings_store = Arc::new(
            SettingsStore::load_or_default(
                dir.path().join("settings.json"),
                dir.path().join("cache"),
            )
            .unwrap(),
        );
        settings_store
            .update(|s| {
                s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
                s.audio_device = "48000/2".into();
                s.auto_mix_mode = AutoMixMode::SmartTransition;
            })
            .unwrap();
        let settings = settings_store.snapshot();

        let engine = Arc::new(Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
        let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

        let items = vec![QueueInsertItem {
            track_id: "trk-wav".into(),
            snapshot_json: None,
        }];
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        coord.seek(1.5).unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
        assert!(coord.native_window.lock().is_some());

        // Intentional recover_audio refreshes last_engine_generation cleanly without false drift.
        coord
            .recover_audio(&settings_store, AudioRecoveryKind::Engine, || Ok(()))
            .unwrap();
        let gen_after_recovery = engine.generation();
        assert_eq!(
            coord.last_engine_generation.load(Ordering::Acquire),
            gen_after_recovery
        );
        coord.poll_native(now_epoch_ms()).unwrap();

        // Resume playback so clock is Playing and native_window is Some.
        coord.play().unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
        assert!(coord.native_window.lock().is_some());

        // Unexpected engine restart outside recover_audio bumps generation -> poll_native pauses & clears native_window.
        engine.restart().unwrap();
        assert!(engine.generation() > gen_after_recovery);
        coord.poll_native(now_epoch_ms()).unwrap();

        let after_drift = coord.snapshot();
        assert_eq!(after_drift.clock.state, PlaybackTransportState::Paused);
        assert!((after_drift.clock.position - 1.5).abs() < 0.5);
        assert!(coord.native_window.lock().is_none());
        assert_eq!(
            coord.last_engine_generation.load(Ordering::Acquire),
            engine.generation()
        );
        let am_snap = coord.automix_snapshot(&settings, None);
        assert_eq!(am_snap.phase, "degraded");
        assert_eq!(am_snap.reason, "service_changed");
    }

    fn write_rhythmic_wav(path: &Path, duration_secs: u32, rate: u32) {
        let channels: u16 = 2;
        let total_frames = duration_secs * rate;
        let data_bytes = total_frames * u32::from(channels) * 2;
        let mut buf = Vec::with_capacity(44 + data_bytes as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        buf.extend_from_slice(b"WAVEfmt ");
        buf.extend_from_slice(&16_u32.to_le_bytes());
        buf.extend_from_slice(&1_u16.to_le_bytes());
        buf.extend_from_slice(&channels.to_le_bytes());
        buf.extend_from_slice(&rate.to_le_bytes());
        buf.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        buf.extend_from_slice(&(channels * 2).to_le_bytes());
        buf.extend_from_slice(&16_u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_bytes.to_le_bytes());
        let two_pi = std::f64::consts::TAU;
        for i in 0..total_frames {
            let t = f64::from(i) / f64::from(rate);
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
        std::fs::write(path, buf).unwrap();
    }

    #[test]
    fn automix_observer_propagates_upcoming_track_decoded_duration_and_avoids_stale_source_range() {
        let dir = tempfile::tempdir().unwrap();
        let wav1 = dir.path().join("track1.wav");
        let wav2 = dir.path().join("track2.wav");
        write_rhythmic_wav(&wav1, 22, 48_000);
        write_rhythmic_wav(&wav2, 22, 48_000);

        let db = TwilightDb::open_in_memory().unwrap();
        // Deliberately store rounded/stale DB metadata duration (22.5s vs actual decoded 22.0s)
        // which exceeds AudioPipeline::prepareAutoMix's < 1e-7s range check unless upcoming_track is used.
        upsert_tracks(
            &db,
            &[
                TrackInput {
                    id: "trk-1".into(),
                    title: "Track One".into(),
                    artist: "Test".into(),
                    album: "Test".into(),
                    codec: "wav".into(),
                    duration: 22.5,
                    source: "local".into(),
                    file_path: wav1.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-2".into(),
                    title: "Track Two".into(),
                    artist: "Test".into(),
                    album: "Test".into(),
                    codec: "wav".into(),
                    duration: 22.5,
                    source: "local".into(),
                    file_path: wav2.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            ],
        )
        .unwrap();

        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let mut settings = AppSettings::default();
        settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        settings.audio_device = "48000/2".into();
        settings.auto_mix_mode = AutoMixMode::SmartTransition;
        settings.auto_mix_stem_mode = "off".into();

        let engine = Arc::new(Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
        let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

        let items = vec![
            QueueInsertItem {
                track_id: "trk-1".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "trk-2".into(),
                snapshot_json: None,
            },
        ];
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut saw_ready = false;
        let mut last_snap = None;
        let mut last_preload = false;
        while std::time::Instant::now() < deadline {
            let _ = engine.pull_bridge_audio(512);
            coord.tick(now_epoch_ms()).unwrap();
            let info = engine.playback_info().unwrap();
            let snap = coord.automix_snapshot(&settings, Some(&info));
            assert_ne!(
                snap.reason, "stale_source_range",
                "Observer must propagate info.upcoming_track.duration_seconds instead of DB duration"
            );
            last_preload = info.preload_ready;
            last_snap = Some(snap.clone());
            if matches!(snap.phase.as_str(), "ready" | "mixing" | "completed") {
                saw_ready = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            saw_ready,
            "AutoMix preparation did not reach ready state: preload_ready={last_preload}, last_snap={last_snap:?}"
        );
        let _ = coord.stop();
    }

    #[test]
    fn rapid_queue_removal_leaving_preload_not_ready_clears_preparing_overlay() {
        let dir = tempfile::tempdir().unwrap();
        let wav_a = dir.path().join("a.wav");
        let wav_b = dir.path().join("b.wav");
        let wav_c = dir.path().join("c.wav");
        let missing_d = dir.path().join("missing_d.wav");
        write_rhythmic_wav(&wav_a, 22, 48_000);
        write_rhythmic_wav(&wav_b, 22, 48_000);
        write_rhythmic_wav(&wav_c, 22, 44_100);

        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[
                TrackInput {
                    id: "trk-a".into(),
                    title: "A".into(),
                    artist: "T".into(),
                    album: "T".into(),
                    codec: "wav".into(),
                    duration: 22.0,
                    source: "local".into(),
                    file_path: wav_a.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-b".into(),
                    title: "B".into(),
                    artist: "T".into(),
                    album: "T".into(),
                    codec: "wav".into(),
                    duration: 22.0,
                    source: "local".into(),
                    file_path: wav_b.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-c".into(),
                    title: "C".into(),
                    artist: "T".into(),
                    album: "T".into(),
                    codec: "wav".into(),
                    duration: 22.0,
                    source: "local".into(),
                    file_path: wav_c.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-d".into(),
                    title: "D".into(),
                    artist: "T".into(),
                    album: "T".into(),
                    codec: "wav".into(),
                    duration: 22.0,
                    source: "local".into(),
                    file_path: missing_d.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            ],
        )
        .unwrap();

        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let mut settings = AppSettings::default();
        settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        settings.audio_device = "48000/2".into();
        settings.auto_mix_mode = AutoMixMode::SmartTransition;
        settings.auto_mix_stem_mode = "off".into();

        let engine = Arc::new(Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
        let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

        let items = ["trk-a", "trk-b", "trk-c", "trk-d"]
            .into_iter()
            .map(|id| QueueInsertItem {
                track_id: id.into(),
                snapshot_json: None,
            })
            .collect::<Vec<_>>();
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let _ = engine.pull_bridge_audio(512);
            coord.tick(now_epoch_ms()).unwrap();
            let info = engine.playback_info().unwrap();
            if info.preload_ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        assert!(engine.playback_info().unwrap().preload_ready);

        // Two rapid queue edits leaving a non-preloadable missing track as next (`preload_ready == false`).
        coord.remove_queue_index(1, None).unwrap();
        coord.remove_queue_index(1, None).unwrap();
        coord.tick(now_epoch_ms()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        coord.tick(now_epoch_ms()).unwrap();

        let info = engine.playback_info().unwrap();
        let snap = coord.automix_snapshot(&settings, Some(&info));
        assert_ne!(
            snap.phase, "preparing",
            "preparing overlay must be cleared when queue edits leave preload_ready=false: {snap:?}"
        );
        assert_eq!(snap.phase, "degraded");
        let _ = coord.stop();
    }

    #[test]
    fn handle_native_host_crash_preserves_live_clock_position_without_intermediate_tick() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("tone.wav");
        write_test_wav(&wav);

        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[TrackInput {
                id: "trk-wav".into(),
                title: "Tone".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 4.0,
                source: "local".into(),
                file_path: wav.to_string_lossy().into_owned(),
                ..Default::default()
            }],
        )
        .unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let mut settings = AppSettings::default();
        settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        settings.audio_device = "48000/2".into();

        let engine = Arc::new(Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
        let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

        let items = vec![QueueInsertItem {
            track_id: "trk-wav".into(),
            snapshot_json: None,
        }];
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        let t0 = now_epoch_ms();
        {
            let mut clk = coord.clock.lock();
            clk.begin(
                PlaybackClockTransition {
                    track_id: "trk-wav".into(),
                    position: 1.5,
                    duration: Some(4.0),
                    rate: Some(1.0),
                    state: Some(PlaybackTransportState::Playing),
                },
                t0,
            );
        }

        // Advance 850ms (< 1500ms prediction gap) without calling tick()/estimate(), then crash-restart host.
        let t_crash = t0 + 850;
        engine.restart().unwrap();
        coord.poll_native(t_crash).unwrap();

        let snap = coord.snapshot();
        assert_eq!(snap.clock.state, PlaybackTransportState::Paused);
        assert!(
            (snap.clock.position - 2.35).abs() < 0.05,
            "expected crash pause position ~2.35s, got {}",
            snap.clock.position
        );
    }

    #[test]
    fn drain_host_crash_events_fences_stale_generations_and_preserves_current() {
        let dir = tempfile::tempdir().unwrap();
        let db = TwilightDb::open_in_memory().unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let settings = AppSettings::default();
        let coord = PlaybackCoordinator::new(db, None, persistence, &settings).unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        coord.engine_events.lock().set_rx(rx);

        // Stale crashes (< 3) + non-crash restart + active crash (== 3)
        tx.send(tae::EngineEvent {
            name: "host-crashed".into(),
            payload_json: r#"{"reason":"old","crashCount":1,"generation":1}"#.into(),
            kind: tae::EngineEventKind::Error,
        })
        .unwrap();
        tx.send(tae::EngineEvent {
            name: "host-fatal".into(),
            payload_json: r#"{"reason":"old_fatal","crashCount":2,"generation":2}"#.into(),
            kind: tae::EngineEventKind::Error,
        })
        .unwrap();
        tx.send(tae::EngineEvent {
            name: "host-restarted".into(),
            payload_json: r#"{"generation":3,"pid":1234}"#.into(),
            kind: tae::EngineEventKind::Other,
        })
        .unwrap();
        tx.send(tae::EngineEvent {
            name: "host-crashed".into(),
            payload_json: r#"{"reason":"current","crashCount":3,"generation":3}"#.into(),
            kind: tae::EngineEventKind::Error,
        })
        .unwrap();

        // Syncing at generation 3 drains < 3 crashes and non-crash events, keeping generation 3 crash.
        coord.engine_events.lock().drain_stale_crash_events(3);
        coord.last_engine_generation.store(4, Ordering::Release);
        // At expected generation 4, the preserved generation-3 event is fenced out.
        assert!(!coord.drain_host_crash_events(4));

        // Re-enqueue generation 2 + 3 crashes and verify drain_host_crash_events(3) triggers on gen 3.
        tx.send(tae::EngineEvent {
            name: "host-crashed".into(),
            payload_json: r#"{"generation":2}"#.into(),
            kind: tae::EngineEventKind::Error,
        })
        .unwrap();
        assert!(!coord.drain_host_crash_events(3));

        tx.send(tae::EngineEvent {
            name: "host-crashed".into(),
            payload_json: r#"{"generation":3}"#.into(),
            kind: tae::EngineEventKind::Error,
        })
        .unwrap();
        assert!(coord.drain_host_crash_events(3));

        // Legacy/untagged crash events without a generation field are conservatively treated as active.
        tx.send(tae::EngineEvent {
            name: "host-crashed".into(),
            payload_json: r#"{"reason":"no_gen"}"#.into(),
            kind: tae::EngineEventKind::Error,
        })
        .unwrap();
        assert!(coord.drain_host_crash_events(99));
    }

    #[cfg(windows)]
    fn terminate_pid_for_test(pid: u32) {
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

    #[cfg(windows)]
    fn wait_host_respawn(engine: &Engine, prev_gen: u64) -> u64 {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        loop {
            let gen_now = engine.generation();
            if gen_now > prev_gen && engine.host_pid().is_some() {
                return gen_now;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for host respawn beyond generation {prev_gen}"
            );
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }

    #[cfg(windows)]
    #[test]
    fn post_respawn_play_after_backoff_tick_stays_playing_across_next_tick() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("track.wav");
        write_rhythmic_wav(&wav, 22, 48_000);

        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[TrackInput {
                id: "trk-1".into(),
                title: "Track One".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: wav.to_string_lossy().into_owned(),
                ..Default::default()
            }],
        )
        .unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let mut settings = AppSettings::default();
        settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        settings.audio_device = "48000/2".into();

        let engine = Arc::new(Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
        let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

        let items = vec![QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        }];
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        coord.seek(1.5).unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        let pid1 = engine.host_pid().unwrap();
        let gen1 = engine.generation();
        terminate_pid_for_test(pid1);

        // Wait briefly for the supervisor to drop the dead client while still in the 250ms backoff.
        let backoff_deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
        while engine.host_pid().is_some() && std::time::Instant::now() < backoff_deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        coord.tick(now_epoch_ms()).unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Paused);
        assert!(coord.native_window.lock().is_none());

        // Wait for respawn without calling tick(), then immediately resume via play().
        let gen2 = wait_host_respawn(&engine, gen1);
        coord.play().unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        // Next tick() must NOT spuriously pause playback due to gen1 -> gen2 drift.
        let _ = engine.pull_bridge_audio(512);
        coord.tick(now_epoch_ms()).unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
        assert_eq!(
            coord.last_engine_generation.load(Ordering::Acquire),
            gen2
        );
        assert!(coord.native_window.lock().is_some());
        let _ = coord.stop();
    }

    #[cfg(windows)]
    #[test]
    fn post_respawn_load_tracks_and_play_without_intermediate_tick_stay_playing() {
        let dir = tempfile::tempdir().unwrap();
        let wav1 = dir.path().join("track1.wav");
        let wav2 = dir.path().join("track2.wav");
        write_rhythmic_wav(&wav1, 22, 48_000);
        write_rhythmic_wav(&wav2, 22, 48_000);

        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[
                TrackInput {
                    id: "trk-1".into(),
                    title: "Track One".into(),
                    artist: "Test".into(),
                    album: "Test".into(),
                    codec: "wav".into(),
                    duration: 22.0,
                    source: "local".into(),
                    file_path: wav1.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-2".into(),
                    title: "Track Two".into(),
                    artist: "Test".into(),
                    album: "Test".into(),
                    codec: "wav".into(),
                    duration: 22.0,
                    source: "local".into(),
                    file_path: wav2.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            ],
        )
        .unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let mut settings = AppSettings::default();
        settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        settings.audio_device = "48000/2".into();

        let engine = Arc::new(Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
        let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

        let items1 = vec![QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        }];
        coord
            .load_tracks(&items1, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        // Probe 3c: crash with NO intermediate tick(), wait for respawn, then load_tracks(..., auto_play=true).
        let pid1 = engine.host_pid().unwrap();
        let gen1 = engine.generation();
        terminate_pid_for_test(pid1);
        let gen2 = wait_host_respawn(&engine, gen1);

        let items2 = vec![QueueInsertItem {
            track_id: "trk-2".into(),
            snapshot_json: None,
        }];
        coord
            .load_tracks(&items2, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        let _ = engine.pull_bridge_audio(512);
        coord.tick(now_epoch_ms()).unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
        assert_eq!(
            coord.last_engine_generation.load(Ordering::Acquire),
            gen2
        );

        // Also cover play() directly after crash + respawn with NO intermediate tick (native_window still Some).
        let pid2 = engine.host_pid().unwrap();
        terminate_pid_for_test(pid2);
        let gen3 = wait_host_respawn(&engine, gen2);
        coord.play().unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        let _ = engine.pull_bridge_audio(512);
        coord.tick(now_epoch_ms()).unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
        assert_eq!(
            coord.last_engine_generation.load(Ordering::Acquire),
            gen3
        );
        let _ = coord.stop();
    }

    #[cfg(windows)]
    #[test]
    fn auto_play_queue_jump_and_enqueue_reject_when_audio_recovery_failed() {
        use crate::{AppCore, AppCorePaths};

        let dir = tempfile::tempdir().unwrap();
        let wav1 = dir.path().join("track1.wav");
        let wav2 = dir.path().join("track2.wav");
        write_test_wav(&wav1);
        write_test_wav(&wav2);

        let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
        app.update_settings(|s| {
            s.watch_library = false;
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
        })
        .unwrap();
        upsert_tracks(
            app.db(),
            &[
                TrackInput {
                    id: "trk-1".into(),
                    title: "Track One".into(),
                    artist: "Test".into(),
                    album: "Test".into(),
                    codec: "wav".into(),
                    duration: 4.0,
                    source: "local".into(),
                    file_path: wav1.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-2".into(),
                    title: "Track Two".into(),
                    artist: "Test".into(),
                    album: "Test".into(),
                    codec: "wav".into(),
                    duration: 4.0,
                    source: "local".into(),
                    file_path: wav2.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            ],
        )
        .unwrap();

        let engine = Arc::new(Engine::new().unwrap());
        app.attach_native_engine(engine).unwrap();

        let items = vec![
            QueueInsertItem {
                track_id: "trk-1".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "trk-2".into(),
                snapshot_json: None,
            },
        ];
        let initial = app
            .playback()
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        assert_eq!(initial.clock.state, PlaybackTransportState::Playing);
        let q_id = initial.window.as_ref().unwrap().queue.id.clone();
        let entry2_id = read_queue_page(app.db(), &q_id, 1, 1)
            .unwrap()
            .items
            .first()
            .unwrap()
            .entry_id
            .clone();

        // Inject a failed manual audio recovery (engine respawns, but phase == Failed).
        assert!(
            app.recover_audio(AudioRecoveryKind::Engine, || {
                Err(tae::TaeError::EngineOperation("injected recovery error".into()))
            })
            .is_err()
        );
        assert_eq!(
            app.playback().audio_recovery_state().phase,
            AudioRecoveryPhase::Failed
        );

        // Both jump_to_queue_index(..., true), jump_to_queue_entry(..., true), and enqueue_items(..., true)
        // must reject via ensure_audio_recovered() without mutating queue or leaving clock Playing.
        assert!(app.playback().jump_to_queue_index(1, None, true).is_err());
        let after_jump = app.playback().snapshot();
        assert_ne!(after_jump.clock.state, PlaybackTransportState::Playing);
        assert_eq!(
            after_jump
                .window
                .as_ref()
                .and_then(|w| w.current.as_ref())
                .map(|c| c.track_id.as_str()),
            Some("trk-1")
        );

        assert!(app.playback().jump_to_queue_entry(&entry2_id, true).is_err());
        assert_ne!(
            app.playback().snapshot().clock.state,
            PlaybackTransportState::Playing
        );

        let extra = vec![QueueInsertItem {
            track_id: "trk-2".into(),
            snapshot_json: None,
        }];
        assert!(app.playback().enqueue_items(&extra, true).is_err());
        let after_enqueue = app.playback().snapshot();
        assert_ne!(after_enqueue.clock.state, PlaybackTransportState::Playing);
        assert_eq!(after_enqueue.window.as_ref().unwrap().queue.total, 2);

        // Non-autoplay selection remains allowed and keeps clock Paused.
        let paused_jump = app.playback().jump_to_queue_index(1, None, false).unwrap();
        assert_eq!(paused_jump.clock.state, PlaybackTransportState::Paused);
        assert_eq!(
            paused_jump
                .window
                .as_ref()
                .and_then(|w| w.current.as_ref())
                .map(|c| c.track_id.as_str()),
            Some("trk-2")
        );

        // Valid recovery restores auto-play queue jump.
        app.recover_audio(AudioRecoveryKind::Engine, || Ok(())).unwrap();
        let resumed = app.playback().jump_to_queue_index(0, None, true).unwrap();
        assert_eq!(resumed.clock.state, PlaybackTransportState::Playing);
        let _ = app.playback().stop();
        app.prepare_shutdown().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn transport_failures_during_crash_backoff_and_fatal_latch_never_leave_clock_playing() {
        let dir = tempfile::tempdir().unwrap();
        let wav1 = dir.path().join("track1.wav");
        let wav2 = dir.path().join("track2.wav");
        write_rhythmic_wav(&wav1, 22, 48_000);
        write_rhythmic_wav(&wav2, 22, 48_000);

        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[
                TrackInput {
                    id: "trk-1".into(),
                    title: "Track One".into(),
                    artist: "Test".into(),
                    album: "Test".into(),
                    codec: "wav".into(),
                    duration: 22.0,
                    source: "local".into(),
                    file_path: wav1.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-2".into(),
                    title: "Track Two".into(),
                    artist: "Test".into(),
                    album: "Test".into(),
                    codec: "wav".into(),
                    duration: 22.0,
                    source: "local".into(),
                    file_path: wav2.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            ],
        )
        .unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let mut settings = AppSettings::default();
        settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        settings.audio_device = "48000/2".into();

        let engine = Arc::new(Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
        let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

        let items = vec![
            QueueInsertItem {
                track_id: "trk-1".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "trk-2".into(),
                snapshot_json: None,
            },
        ];
        let initial = coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        let q_id = initial.window.as_ref().unwrap().queue.id.clone();
        assert_eq!(initial.clock.state, PlaybackTransportState::Playing);

        // Phase A: Crash #1 -> wait until supervisor clears client during 500ms backoff (NO tick()).
        let pid1 = engine.host_pid().unwrap();
        let gen1 = engine.generation();
        terminate_pid_for_test(pid1);
        let backoff_deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while engine.host_pid().is_some() && std::time::Instant::now() < backoff_deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            engine.host_pid().is_none(),
            "expected dead host client to remain cleared during backoff"
        );

        // Even starting from clock.state == Playing, failing transport calls during backoff
        // must NEVER leave snapshot().clock.state == Playing.
        assert!(coord.play().is_err());
        assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        assert!(coord.jump_to_queue_index(1, None, true).is_err());
        assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        let extra = vec![QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        }];
        assert!(coord.enqueue_items(&extra, true).is_err());
        assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        assert!(coord.next(true).is_err());
        assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        assert!(
            coord
                .bind_queue(&q_id, PlaybackOrderMode::Sequential, true, 0.0)
                .is_err()
        );
        assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        // Phase B: Wait for respawn #1, resume Playing, then trip crashes #2 and #3 to enter host-fatal latch.
        let gen2 = wait_host_respawn(&engine, gen1);
        coord.play().unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        let pid2 = engine.host_pid().unwrap();
        terminate_pid_for_test(pid2);
        let _gen3 = wait_host_respawn(&engine, gen2);
        let pid3 = engine.host_pid().unwrap();
        terminate_pid_for_test(pid3);

        let fatal_deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while engine.host_unavailable_reason().is_none()
            && std::time::Instant::now() < fatal_deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        assert!(
            engine.host_unavailable_reason().is_some(),
            "expected host-fatal latch after 3 short-lived crashes"
        );

        // Fatal latch must reject all auto-playing transport methods without leaving clock Playing.
        assert!(coord.play().is_err());
        assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        assert!(coord.jump_to_queue_index(0, None, true).is_err());
        assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        assert!(coord.enqueue_items(&extra, true).is_err());
        assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        assert!(coord.next(true).is_err());
        assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        assert!(
            coord
                .bind_queue(&q_id, PlaybackOrderMode::Sequential, true, 0.0)
                .is_err()
        );
        assert_ne!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
    }

    #[cfg(windows)]
    #[test]
    fn previous_restart_during_backoff_and_post_respawn_without_tick_stays_consistent() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("track.wav");
        write_rhythmic_wav(&wav, 22, 48_000);

        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[TrackInput {
                id: "trk-1".into(),
                title: "Track One".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: wav.to_string_lossy().into_owned(),
                ..Default::default()
            }],
        )
        .unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let mut settings = AppSettings::default();
        settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        settings.audio_device = "48000/2".into();

        let engine = Arc::new(Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
        let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

        let items = vec![QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        }];
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        coord.seek(5.5).unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);

        // Case A: Crash #1 -> during 500ms backoff (no tick()), previous(true) at pos > 3s
        // must return Err, demote clock to Paused, and preserve cur_pos (>= 5.4s).
        let pid1 = engine.host_pid().unwrap();
        let gen1 = engine.generation();
        terminate_pid_for_test(pid1);
        let backoff_deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while engine.host_pid().is_some() && std::time::Instant::now() < backoff_deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            engine.host_pid().is_none(),
            "expected dead host client to remain cleared during backoff"
        );

        assert!(coord.previous(true).is_err());
        let after_backoff = coord.snapshot();
        assert_eq!(after_backoff.clock.state, PlaybackTransportState::Paused);
        assert!(
            after_backoff.clock.position >= 5.4,
            "expected backoff previous(true) failure to preserve cur_pos, got {}",
            after_backoff.clock.position
        );

        // After respawn #1 (with clock Paused at >= 5.4s, no tick()), previous(true) restarts at 0.0 Playing.
        let gen2 = wait_host_respawn(&engine, gen1);
        let restarted_from_paused = coord.previous(true).unwrap();
        assert_eq!(
            restarted_from_paused.clock.state,
            PlaybackTransportState::Playing
        );
        assert!(restarted_from_paused.clock.position < 0.5);
        let info2 = coord.native_playback_info().unwrap().unwrap();
        assert_eq!(info2.state, tae::PlaybackState::Playing);
        assert!(!info2.source.is_empty());
        assert_eq!(coord.last_engine_generation.load(Ordering::Acquire), gen2);

        // Case B: Seek > 3s while Playing, then crash #2 + wait for respawn #2 with NO intermediate tick()
        // so clock.state is still Playing while generation != last_engine_generation.
        coord.seek(6.0).unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
        let pid2 = engine.host_pid().unwrap();
        terminate_pid_for_test(pid2);
        let gen3 = wait_host_respawn(&engine, gen2);

        let restarted_no_tick = coord.previous(true).unwrap();
        assert_eq!(restarted_no_tick.clock.state, PlaybackTransportState::Playing);
        assert!(restarted_no_tick.clock.position < 0.5);
        assert_eq!(coord.last_engine_generation.load(Ordering::Acquire), gen3);
        let info3 = coord.native_playback_info().unwrap().unwrap();
        assert_eq!(info3.state, tae::PlaybackState::Playing);
        assert!(!info3.source.is_empty());

        let _ = engine.pull_bridge_audio(512);
        coord.tick(now_epoch_ms()).unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
        let _ = coord.stop();
    }

    #[cfg(windows)]
    #[test]
    fn paused_seek_across_crash_and_respawn_preserves_position_for_play() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("track.wav");
        write_rhythmic_wav(&wav, 22, 48_000);

        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[TrackInput {
                id: "trk-1".into(),
                title: "Track One".into(),
                artist: "Test".into(),
                album: "Test".into(),
                codec: "wav".into(),
                duration: 22.0,
                source: "local".into(),
                file_path: wav.to_string_lossy().into_owned(),
                ..Default::default()
            }],
        )
        .unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let mut settings = AppSettings::default();
        settings.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
        settings.audio_device = "48000/2".into();

        let engine = Arc::new(Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(Arc::clone(&engine));
        let coord = PlaybackCoordinator::new(db, Some(stack), persistence, &settings).unwrap();

        let items = vec![QueueInsertItem {
            track_id: "trk-1".into(),
            snapshot_json: None,
        }];
        coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        coord.pause().unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Paused);

        // Crash while Paused and wait for respawn with NO intermediate tick() (generation drift).
        let pid1 = engine.host_pid().unwrap();
        let gen1 = engine.generation();
        terminate_pid_for_test(pid1);
        let gen2 = wait_host_respawn(&engine, gen1);

        let sought = coord.seek(6.2).unwrap();
        assert_eq!(sought.clock.state, PlaybackTransportState::Paused);
        assert!((sought.clock.position - 6.2).abs() < 0.05);

        // Subsequent play() syncs respawned host at 6.2s and stays Playing across tick().
        let resumed = coord.play().unwrap();
        assert_eq!(resumed.clock.state, PlaybackTransportState::Playing);
        assert_eq!(coord.last_engine_generation.load(Ordering::Acquire), gen2);
        let info = coord.native_playback_info().unwrap().unwrap();
        assert_eq!(info.state, tae::PlaybackState::Playing);
        assert!(
            info.position >= 6.1,
            "expected native position >= 6.1s after paused seek + play, got {}",
            info.position
        );

        let _ = engine.pull_bridge_audio(512);
        coord.tick(now_epoch_ms()).unwrap();
        assert_eq!(coord.snapshot().clock.state, PlaybackTransportState::Playing);
        let _ = coord.stop();
    }

    #[cfg(windows)]
    #[test]
    fn on_track_ended_rejects_when_audio_recovery_failed() {
        use crate::{AppCore, AppCorePaths};

        let dir = tempfile::tempdir().unwrap();
        let wav1 = dir.path().join("track1.wav");
        let wav2 = dir.path().join("track2.wav");
        write_test_wav(&wav1);
        write_test_wav(&wav2);

        let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
        app.update_settings(|s| {
            s.watch_library = false;
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
        })
        .unwrap();
        upsert_tracks(
            app.db(),
            &[
                TrackInput {
                    id: "trk-1".into(),
                    title: "Track One".into(),
                    artist: "Test".into(),
                    album: "Test".into(),
                    codec: "wav".into(),
                    duration: 4.0,
                    source: "local".into(),
                    file_path: wav1.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-2".into(),
                    title: "Track Two".into(),
                    artist: "Test".into(),
                    album: "Test".into(),
                    codec: "wav".into(),
                    duration: 4.0,
                    source: "local".into(),
                    file_path: wav2.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            ],
        )
        .unwrap();

        let engine = Arc::new(Engine::new().unwrap());
        app.attach_native_engine(engine).unwrap();
        let items = vec![
            QueueInsertItem {
                track_id: "trk-1".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "trk-2".into(),
                snapshot_json: None,
            },
        ];
        app.playback()
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();

        assert!(
            app.recover_audio(AudioRecoveryKind::Engine, || {
                Err(tae::TaeError::EngineOperation("injected recovery error".into()))
            })
            .is_err()
        );
        assert_eq!(
            app.playback().audio_recovery_state().phase,
            AudioRecoveryPhase::Failed
        );

        assert!(app.playback().on_track_ended().is_err());
        let snap = app.playback().snapshot();
        assert_ne!(snap.clock.state, PlaybackTransportState::Playing);
        assert_eq!(
            snap.window
                .as_ref()
                .and_then(|w| w.current.as_ref())
                .map(|c| c.track_id.as_str()),
            Some("trk-1")
        );
        app.prepare_shutdown().unwrap();
    }

    #[test]
    fn clock_ingest_ignores_transient_idle_during_startup_ramp_and_recovers_at_zero_pos() {
        let t0 = 1_000_000_i64;
        let mut clock = PlaybackSessionClock::new(t0);
        clock.begin(
            PlaybackClockTransition {
                track_id: "trk-1".into(),
                position: 0.0,
                duration: Some(180.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            t0,
        );
        // 100ms after start: transient Idle at 0.0s must be rejected so Playing is preserved.
        let r1 = clock.ingest(PlaybackClockSample {
            track_id: "trk-1".into(),
            epoch: clock.epoch(),
            position: 0.0,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Idle),
            sampled_at_ms: t0 + 100,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(!r1.accepted);
        assert_eq!(r1.reason, Some(PlaybackClockRejectReason::TransitionMismatch));
        assert_eq!(clock.snapshot().state, PlaybackTransportState::Playing);

        // > 500ms (e.g. 800ms): genuine Idle at 0.0s is accepted (F07-T2-02 missing/corrupt file).
        let r2 = clock.ingest(PlaybackClockSample {
            track_id: "trk-1".into(),
            epoch: clock.epoch(),
            position: 0.0,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Idle),
            sampled_at_ms: t0 + 800,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(r2.accepted);
        assert_eq!(clock.snapshot().state, PlaybackTransportState::Idle);

        // Recovery from Idle -> Playing at pos == 0.0 must NOT be swallowed by interpolating early return.
        let r3 = clock.ingest(PlaybackClockSample {
            track_id: "trk-1".into(),
            epoch: clock.epoch(),
            position: 0.0,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: t0 + 900,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(r3.accepted);
        assert_eq!(clock.snapshot().state, PlaybackTransportState::Playing);
    }

    #[test]
    fn clock_ingest_adopts_positive_duration_when_behind_and_advanced() {
        let t0 = 1_000_000_i64;
        let mut clock = PlaybackSessionClock::new(t0);
        clock.begin(
            PlaybackClockTransition {
                track_id: "radio:coast".into(),
                position: 0.0,
                duration: Some(0.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            t0,
        );
        assert_eq!(clock.snapshot().duration, 0.0);

        // Prediction at t0+600ms is 0.6s while native sample is at 0.25s (behind > 0 && advanced).
        let res = clock.ingest(PlaybackClockSample {
            track_id: "radio:coast".into(),
            epoch: clock.epoch(),
            position: 0.25,
            duration: Some(24.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: t0 + 600,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(res.accepted);
        assert!(!res.advanced);
        assert_eq!(res.snapshot.duration, 24.0);
        assert_eq!(res.snapshot.revision, 2);
        assert_eq!(res.snapshot.sampled_at_ms, t0 + 600);
        assert_eq!(clock.snapshot().duration, 24.0);
    }

    #[test]
    fn clock_ingest_allows_loading_to_playing_when_behind_and_advanced() {
        let t0 = 1_000_000_i64;
        let mut clock = PlaybackSessionClock::new(t0);
        clock.begin(
            PlaybackClockTransition {
                track_id: "radio:coast".into(),
                position: 0.0,
                duration: Some(0.0),
                rate: Some(1.0),
                state: None,
            },
            t0,
        );
        assert_eq!(clock.snapshot().state, PlaybackTransportState::Loading);
        let rev_before = clock.snapshot().revision;

        // First Playing sample arrives behind predicted playhead (0.25 < 0.60) and advanced (> 0.05).
        let res = clock.ingest(PlaybackClockSample {
            track_id: "radio:coast".into(),
            epoch: clock.epoch(),
            position: 0.25,
            duration: Some(24.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: t0 + 600,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(res.accepted);
        assert!(res.advanced);
        assert_eq!(res.snapshot.state, PlaybackTransportState::Playing);
        assert_eq!(res.snapshot.duration, 24.0);
        assert_eq!(res.snapshot.position, 0.25);
        assert_eq!(res.snapshot.revision, rev_before + 1);
        assert_eq!(clock.snapshot().state, PlaybackTransportState::Playing);

        // Subsequent same-state Playing sample behind predicted anchor (0.50 < 0.85) stays smooth.
        let res2 = clock.ingest(PlaybackClockSample {
            track_id: "radio:coast".into(),
            epoch: clock.epoch(),
            position: 0.50,
            duration: Some(24.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: t0 + 1200,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(res2.accepted);
        assert!(!res2.advanced);
        assert_eq!(res2.snapshot.state, PlaybackTransportState::Playing);
    }

    #[test]
    fn clock_ingest_allows_playing_to_loading_when_behind_and_advanced() {
        let t0 = 1_000_000_i64;
        let mut clock = PlaybackSessionClock::new(t0);
        clock.begin(
            PlaybackClockTransition {
                track_id: "trk-buf".into(),
                position: 0.0,
                duration: Some(180.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            t0,
        );
        let r1 = clock.ingest(PlaybackClockSample {
            track_id: "trk-buf".into(),
            epoch: clock.epoch(),
            position: 1.0,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: t0 + 1000,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(r1.accepted);

        // At t0+1500, predicted position is 1.5s; native reports Buffering/Loading at 1.2s (> 1.05).
        let r2 = clock.ingest(PlaybackClockSample {
            track_id: "trk-buf".into(),
            epoch: clock.epoch(),
            position: 1.2,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Loading),
            sampled_at_ms: t0 + 1500,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(r2.accepted);
        assert_eq!(r2.snapshot.state, PlaybackTransportState::Loading);
        assert_eq!(clock.snapshot().state, PlaybackTransportState::Loading);
    }

    #[test]
    fn clock_ingest_applies_rate_change_when_behind_and_advanced() {
        let t0 = 1_000_000_i64;
        let mut clock = PlaybackSessionClock::new(t0);
        clock.begin(
            PlaybackClockTransition {
                track_id: "trk-rate".into(),
                position: 0.0,
                duration: Some(0.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            t0,
        );
        let rev_before = clock.snapshot().revision;
        let res = clock.ingest(PlaybackClockSample {
            track_id: "trk-rate".into(),
            epoch: clock.epoch(),
            position: 0.25,
            duration: Some(24.0),
            rate: Some(2.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: t0 + 600,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(res.accepted);
        assert_eq!(res.snapshot.rate, 2.0);
        assert_eq!(res.snapshot.duration, 24.0);
        assert_eq!(res.snapshot.revision, rev_before + 1);
    }

    #[test]
    fn clock_ingest_applies_rate_change_when_not_advanced() {
        let t0 = 1_000_000_i64;
        let mut clock = PlaybackSessionClock::new(t0);
        clock.begin(
            PlaybackClockTransition {
                track_id: "trk-rate-steady".into(),
                position: 5.0,
                duration: Some(30.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            t0,
        );
        let rev_before = clock.snapshot().revision;
        let res = clock.ingest(PlaybackClockSample {
            track_id: "trk-rate-steady".into(),
            epoch: clock.epoch(),
            position: 5.0,
            duration: Some(30.0),
            rate: Some(1.5),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: t0 + 250,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(res.accepted);
        assert!((res.snapshot.rate - 1.5).abs() < 1e-6);
        assert_eq!(res.snapshot.revision, rev_before + 1);
    }

    #[test]
    fn clock_ingest_bumps_revision_when_adopting_duration_when_not_advanced() {
        let t0 = 1_000_000_i64;
        let mut clock = PlaybackSessionClock::new(t0);
        clock.begin(
            PlaybackClockTransition {
                track_id: "trk-dur-steady".into(),
                position: 0.0,
                duration: Some(0.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            t0,
        );
        let rev_before = clock.snapshot().revision;
        let res = clock.ingest(PlaybackClockSample {
            track_id: "trk-dur-steady".into(),
            epoch: clock.epoch(),
            position: 0.0,
            duration: Some(42.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: t0 + 250,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(res.accepted);
        assert_eq!(res.snapshot.duration, 42.0);
        assert_eq!(res.snapshot.revision, rev_before + 1);
    }

    #[test]
    fn stream_title_cache_scopes_to_live_occurrence_and_clears_on_stop() {
        let dir = tempfile::tempdir().unwrap();
        let db = TwilightDb::open_in_memory().unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback.json"),
            dir.path().join("queue.json"),
        );
        let coord =
            PlaybackCoordinator::new(db, None, persistence, &AppSettings::default()).unwrap();
        let radio_snap = serde_json::json!({
            "title": "Night FM",
            "artist": "Radio",
            "source": "radio",
            "radioStationId": "st-1",
            "duration": 0.0
        })
        .to_string();
        let st = coord
            .load_tracks(
                &[
                    QueueInsertItem {
                        track_id: "radio:st-1".into(),
                        snapshot_json: Some(radio_snap),
                    },
                    QueueInsertItem {
                        track_id: "local:trk-2".into(),
                        snapshot_json: Some(
                            serde_json::json!({ "title": "Song 2", "source": "local", "duration": 20.0 })
                                .to_string(),
                        ),
                    },
                ],
                0,
                PlaybackOrderMode::Sequential,
                "radio",
                false,
            )
            .unwrap();
        let occ1 = st.window.as_ref().unwrap().current.as_ref().unwrap().entry_id.clone();

        // Simulate cached stream_title for active occurrence
        *coord.stream_title.lock() = Some((occ1.clone(), "Night Radio — Track B".into()));
        assert_eq!(
            coord.snapshot().stream_title.as_deref(),
            Some("Night Radio — Track B")
        );

        // Stale occurrence ID is never leaked onto a different occurrence
        *coord.stream_title.lock() = Some(("stale-occ".into(), "Wrong".into()));
        assert_eq!(coord.snapshot().stream_title, None);

        // Stop clears cached stream_title
        *coord.stream_title.lock() = Some((occ1, "Night Radio — Track B".into()));
        assert!(coord.stop().unwrap().stream_title.is_none());
    }

    #[test]
    fn automatic_queue_skips_newly_banned_tracks_on_next_previous_and_lookahead() {
        let dir = tempfile::tempdir().unwrap();
        let db = TwilightDb::open_in_memory().unwrap();
        upsert_tracks(
            &db,
            &[
                TrackInput {
                    id: "trk-1".into(),
                    title: "One".into(),
                    artist: "A1".into(),
                    album: "Al1".into(),
                    codec: "wav".into(),
                    duration: 120.0,
                    source: "local".into(),
                    file_path: dir.path().join("1.wav").to_string_lossy().into_owned(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-2".into(),
                    title: "Two".into(),
                    artist: "A2".into(),
                    album: "Al2".into(),
                    codec: "wav".into(),
                    duration: 120.0,
                    source: "local".into(),
                    file_path: dir.path().join("2.wav").to_string_lossy().into_owned(),
                    ..Default::default()
                },
                TrackInput {
                    id: "trk-3".into(),
                    title: "Three".into(),
                    artist: "A3".into(),
                    album: "Al3".into(),
                    codec: "wav".into(),
                    duration: 120.0,
                    source: "local".into(),
                    file_path: dir.path().join("3.wav").to_string_lossy().into_owned(),
                    ..Default::default()
                },
            ],
        )
        .unwrap();

        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let coord = PlaybackCoordinator::new(db.clone(), None, persistence, &AppSettings::default())
            .unwrap();
        let fm_items = vec![
            QueueInsertItem {
                track_id: "ncm:101".into(),
                snapshot_json: Some(
                    r#"{"id":"ncm:101","source":"ncm","title":"One","streamUrl":"https://example.com/1.mp3","duration":120}"#
                        .into(),
                ),
            },
            QueueInsertItem {
                track_id: "ncm:102".into(),
                snapshot_json: Some(
                    r#"{"id":"ncm:102","source":"ncm","title":"Two","streamUrl":"https://example.com/2.mp3","duration":120}"#
                        .into(),
                ),
            },
            QueueInsertItem {
                track_id: "ncm:103".into(),
                snapshot_json: Some(
                    r#"{"id":"ncm:103","source":"ncm","title":"Three","streamUrl":"https://example.com/3.mp3","duration":120}"#
                        .into(),
                ),
            },
        ];
        let q = twilight_db::queue::create_library_queue(
            &db,
            None,
            &fm_items,
            QueueOrder::Original,
            Some(QueuePlayMode::Sequential),
            Some(0),
            "streaming",
            Some(r#"{"providerId":"ncm","personalized":{"key":"fm"}}"#),
        )
        .unwrap();
        coord
            .bind_queue(&q.id, PlaybackOrderMode::Sequential, false, 0.0)
            .unwrap();

        // Ban ncm:102 recording after the personalized FM queue was created.
        db.write(|c| {
            let target_key = twilight_db::personal::build_target_key(
                "identity",
                "recording",
                "rec-ban-102",
            );
            c.execute(
                "INSERT INTO metadata_identity_links (id, entity_id, kind, revision, target_id, state)
                 VALUES ('link-ban-102', 'ent-ban-102', 'recording', 1, 'rec-ban-102', 'confirmed')",
                [],
            )?;
            c.execute(
                "INSERT INTO metadata_identity_refs (provider, kind, id_type, value, target_id)
                 VALUES ('ncm', 'recording', 'native', '102', 'rec-ban-102')",
                [],
            )?;
            c.execute(
                "INSERT INTO personal_preference_values (target_key, state, revision, updated_at)
                 VALUES (?1, 'ban', 1, 1)",
                [target_key],
            )?;
            Ok(())
        })
        .unwrap();

        let win = coord.snapshot().window.unwrap();
        let native = coord.native_items(
            &win,
            PlaybackOrderMode::Sequential,
            &mut NativeBaseItems::default(),
        );
        assert_eq!(native.len(), 2);
        assert_eq!(native[1].source, "https://example.com/3.mp3");

        let after_next = coord.next(false).unwrap();
        assert_eq!(
            after_next.window.as_ref().unwrap().current.as_ref().unwrap().track_id,
            "ncm:103"
        );
        let after_prev = coord.previous(false).unwrap();
        assert_eq!(
            after_prev.window.as_ref().unwrap().current.as_ref().unwrap().track_id,
            "ncm:101"
        );
        let (after_eof, ended) = coord.on_track_ended().unwrap();
        assert!(!ended);
        assert_eq!(
            after_eof.window.as_ref().unwrap().current.as_ref().unwrap().track_id,
            "ncm:103"
        );

        // Non-personalized local queue is NOT filtered even in Heart mode.
        let local_items = vec![
            QueueInsertItem {
                track_id: "trk-1".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "trk-2".into(),
                snapshot_json: None,
            },
            QueueInsertItem {
                track_id: "trk-3".into(),
                snapshot_json: None,
            },
        ];
        let local_q = twilight_db::queue::create_library_queue(
            &db,
            None,
            &local_items,
            QueueOrder::Original,
            Some(QueuePlayMode::Sequential),
            Some(0),
            "library",
            None,
        )
        .unwrap();
        coord
            .bind_queue(&local_q.id, PlaybackOrderMode::Heart, false, 0.0)
            .unwrap();
        let local_next = coord.next(false).unwrap();
        assert_eq!(
            local_next.window.as_ref().unwrap().current.as_ref().unwrap().track_id,
            "trk-2"
        );
    }

    #[test]
    fn long_resume_natural_end_does_not_write_and_shutdown_flushes_latest_seek() {
        let dir = tempfile::tempdir().unwrap();
        let db = TwilightDb::open_in_memory().unwrap();
        let persistence = PlaybackWorkspacePersistence::new(dir.path().join("playback.json"), dir.path().join("queue.json"));
        let coord = PlaybackCoordinator::new(db.clone(), None, persistence, &AppSettings::default()).unwrap();
        let item = QueueInsertItem { track_id: "long".into(), snapshot_json: Some(r#"{"id":"long","filePath":"C:/Music/long.wav","duration":1260}"#.into()) };
        coord.load_tracks(std::slice::from_ref(&item),0,PlaybackOrderMode::Sequential,"library",true).unwrap();
        coord.seek(160.).unwrap();
        coord.finish_listening_session(now_epoch_ms(),true);
        assert!(coord.bookmarks_state().unwrap().items.is_empty());
        coord.load_tracks(&[item],0,PlaybackOrderMode::Sequential,"library",true).unwrap();
        coord.seek(220.).unwrap();
        coord.pause().unwrap();
        let before=coord.bookmarks_state().unwrap();
        assert!((before.items[0].position_seconds-220.).abs()<1.);
        coord.seek(85.).unwrap();
        coord.flush_resume_bookmark().unwrap();
        // Reopen the service against persisted storage rather than using the previous projection.
        let service = playback_bookmarks::BookmarksService::new(db);
        let (entry,duration,live)=coord.current_entry_with_duration();
        let after=service.list_for_entry(entry.as_ref(),duration,live,0.).unwrap();
        assert_eq!(after.items.len(),1);
        assert!((after.resume_offer.unwrap().position_seconds-85.).abs()<0.1);
    }

    #[test]
    fn displayed_bookmark_commands_cannot_retarget_a_duplicate_or_overwrite_a_new_edit() {
        let dir = tempfile::tempdir().unwrap();
        let db = TwilightDb::open_in_memory().unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback.json"), dir.path().join("queue.json"),
        );
        let coord = PlaybackCoordinator::new(db, None, persistence, &AppSettings::default()).unwrap();
        let track = QueueInsertItem {
            track_id:"song".into(),
            snapshot_json:Some(r#"{"id":"song","filePath":"C:/Music/song.wav","duration":180}"#.into()),
        };
        coord.load_tracks(&[track.clone(),track],0,PlaybackOrderMode::Sequential,"library",false).unwrap();
        let first = BookmarkSelection::from(&coord.bookmarks_state().unwrap());
        coord.seek(23.).unwrap();
        coord.apply_bookmark_command(&first,BookmarkCommand::Add(Some("first".into()))).unwrap();
        let listed=coord.bookmarks_state().unwrap();
        let id=listed.items[0].id.clone();
        assert_eq!(listed.items[0].position_seconds,23.);
        assert!(coord.apply_bookmark_command(&first,BookmarkCommand::Remove(id.clone())).is_err());
        let first=BookmarkSelection::from(&listed);
        coord.next(false).unwrap();
        let second=coord.bookmarks_state().unwrap();
        assert_eq!(second.track_id,first.track_id);
        assert_ne!(second.occurrence_id,first.occurrence_id);
        for command in [BookmarkCommand::Add(None),BookmarkCommand::Seek(id.clone()),BookmarkCommand::DismissResume] {
            assert!(coord.apply_bookmark_command(&first,command).is_err());
        }
        assert_eq!(coord.bookmarks_state().unwrap().items.len(),1);
        let current=BookmarkSelection::from(&second);
        coord.apply_bookmark_command(&current,BookmarkCommand::Rename(id.clone(),"renamed".into())).unwrap();
        assert!(coord.apply_bookmark_command(&current,BookmarkCommand::Remove(id.clone())).is_err());
        let updated=coord.bookmarks_state().unwrap();
        assert_eq!(updated.items[0].label,"renamed");
        let current=BookmarkSelection::from(&updated);
        assert_eq!(coord.apply_bookmark_command(&current,BookmarkCommand::Seek(id.clone())).unwrap().unwrap().clock.position,23.);
        coord.apply_bookmark_command(&current,BookmarkCommand::Remove(id)).unwrap();
        assert!(coord.bookmarks_state().unwrap().items.is_empty());
    }

    #[test]
    fn coordinator_ab_loop_fencing_reset_and_wraparound_rewind() {
        let dir = tempfile::tempdir().unwrap();
        let db = TwilightDb::open_in_memory().unwrap();
        let persistence = PlaybackWorkspacePersistence::new(
            dir.path().join("playback-session.json"),
            dir.path().join("queue-workspace.json"),
        );
        let coord = PlaybackCoordinator::new(db, None, persistence, &AppSettings::default())
            .unwrap();
        let items = vec![
            QueueInsertItem {
                track_id: "trk-1".into(),
                snapshot_json: Some(r#"{"filePath":"C:/Music/a.wav","duration":180}"#.into()),
            },
            QueueInsertItem {
                track_id: "trk-2".into(),
                snapshot_json: Some(r#"{"filePath":"C:/Music/b.wav","duration":180}"#.into()),
            },
        ];
        let st = coord
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "manual", true)
            .unwrap();
        let occ1 = st.window.as_ref().unwrap().current.as_ref().unwrap().entry_id.clone();

        let ab0 = coord.ab_loop_state();
        assert!(ab0.available);
        assert_eq!(ab0.mode, AbLoopMode::Off);

        let ab_a = coord.set_ab_loop_a(ab0.revision, &occ1, Some(20.0)).unwrap();
        assert_eq!(ab_a.mode, AbLoopMode::Pending);
        assert!(coord.set_ab_loop_b(ab_a.revision, &occ1, Some(10.0)).is_err());
        let ab_b = coord.set_ab_loop_b(ab_a.revision, &occ1, Some(45.0)).unwrap();
        assert_eq!(ab_b.mode, AbLoopMode::Soft);

        // Changing track resets A-B loop and rejects old occurrence ID.
        coord.next(true).unwrap();
        let ab_next = coord.ab_loop_state();
        assert_eq!(ab_next.mode, AbLoopMode::Off);
        assert_ne!(ab_next.occurrence_id.as_deref(), Some(occ1.as_str()));
        assert!(coord.set_ab_loop_a(ab_b.revision, &occ1, Some(5.0)).is_err());

        // Expected rewind on A-B loop wraparound is accepted by clock.
        let occ2 = ab_next.occurrence_id.unwrap();
        let a2 = coord.set_ab_loop_a(ab_next.revision, &occ2, Some(10.0)).unwrap();
        let _b2 = coord.set_ab_loop_b(a2.revision, &occ2, Some(30.0)).unwrap();
        let now = now_epoch_ms();
        let mut clk = PlaybackSessionClock::new(now);
        clk.begin(
            PlaybackClockTransition {
                track_id: "trk-2".into(),
                position: 10.0,
                duration: Some(180.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            now,
        );
        let _ = clk.ingest(PlaybackClockSample {
            track_id: "trk-2".into(),
            epoch: clk.epoch(),
            position: 29.9,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: now + 1000,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        let wrap = clk.ingest(PlaybackClockSample {
            track_id: "trk-2".into(),
            epoch: clk.epoch(),
            position: 10.1,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: now + 1100,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: true,
        });
        assert!(wrap.accepted);
        assert!((wrap.snapshot.position - 10.1).abs() < 0.01);
    }

    #[cfg(windows)]
    #[test]
    fn loudness_cache_size_and_clear_reset_disk_file_and_in_memory_lru() {
        use crate::{AppCore, AppCorePaths};

        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("tone.wav");
        write_rhythmic_wav(&wav, 8, 48_000);

        let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
        app.update_settings(|s| {
            s.watch_library = false;
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
        })
        .unwrap();
        let engine = Arc::new(Engine::new().unwrap());
        app.attach_native_engine(engine).unwrap();

        let rack = &app.playback().native().unwrap().dsp;
        let base = rack.rack_state();
        let mut r = base.clone();
        r.processing.dsp_enabled = true;
        r.processing.direct_mode = false;
        r.processing.volume_normalization = tae::ReplayGainMode::Loudnorm;
        r.graph = serde_json::from_value(serde_json::json!({
            "version": 3,
            "enabled": true,
            "nodes": [{
                "id": "rg",
                "type": "replayGain",
                "enabled": true,
                "params": { "mode": "loudnorm", "targetLufs": -23.0, "truePeakCeilingDb": -1.0, "fallbackDb": -4.0 }
            }]
        }))
        .unwrap();
        app.save_dsp_rack(&base, r).unwrap();

        let item = QueueInsertItem {
            track_id: "synth-loudnorm".into(),
            snapshot_json: Some(serde_json::json!({ "source": wav, "duration": 8.0 }).to_string()),
        };
        app.playback()
            .load_tracks(&[item], 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while app.playback().loudness_cache_size().unwrap() == 0 {
            app.playback().tick(now_epoch_ms()).unwrap();
            assert!(std::time::Instant::now() < deadline, "loudness cache file never written");
            std::thread::sleep(std::time::Duration::from_millis(40));
        }

        assert!(app.playback().loudness_cache_size().unwrap() > 0);
        app.playback().clear_loudness_cache().unwrap();
        assert_eq!(app.playback().loudness_cache_size().unwrap(), 0);
        let cache_file = dir.path().join("data").join("loudness-analysis-cache.json");
        assert!(!cache_file.exists());
        assert_eq!(app.playback().loudnorm_status(), "");

        // Re-observing the same currently playing track must re-analyze & repopulate cache.
        let deadline2 = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while app.playback().loudness_cache_size().unwrap() == 0 {
            app.playback().tick(now_epoch_ms()).unwrap();
            assert!(
                std::time::Instant::now() < deadline2,
                "same-track re-observe after clear never repopulated loudness cache"
            );
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        assert!(cache_file.exists());

        app.prepare_shutdown().unwrap();
    }

    #[test]
    fn clock_startup_playing_heartbeat_and_set_transport_grace() {
        let mut clk = PlaybackSessionClock::new(1_000);
        clk.begin(
            PlaybackClockTransition {
                track_id: "t1".into(),
                position: 0.0,
                duration: Some(0.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Playing),
            },
            1_000,
        );
        // Transient Idle inside 500ms grace is rejected
        let r1 = clk.ingest(PlaybackClockSample {
            track_id: "t1".into(),
            epoch: 1,
            position: 0.0,
            duration: Some(0.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Idle),
            sampled_at_ms: 1_050,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(!r1.accepted);
        // Zero-pos Playing heartbeat at +480ms refreshes last_progress_at_ms and fills duration
        let r2 = clk.ingest(PlaybackClockSample {
            track_id: "t1".into(),
            epoch: 1,
            position: 0.0,
            duration: Some(180.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Playing),
            sampled_at_ms: 1_480,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(r2.accepted);
        assert_eq!(clk.snapshot().duration, 180.0);
        // 1120ms later (< max_prediction_gap_ms 1500ms) must remain Playing, NOT Stalled!
        let est = clk.estimate(2_600).unwrap();
        assert_eq!(est.state, PlaybackTransportState::Playing);
        assert!(!est.needs_resync);

        // begin(Paused) + >500ms sync delay -> set_transport(Playing) refreshes transition_at_ms
        let mut clk2 = PlaybackSessionClock::new(10_000);
        clk2.begin(
            PlaybackClockTransition {
                track_id: "t2".into(),
                position: 0.0,
                duration: Some(120.0),
                rate: Some(1.0),
                state: Some(PlaybackTransportState::Paused),
            },
            10_000,
        );
        clk2.set_transport(PlaybackTransportState::Playing, None, 10_550);
        let r3 = clk2.ingest(PlaybackClockSample {
            track_id: "t2".into(),
            epoch: 1,
            position: 0.0,
            duration: Some(120.0),
            rate: Some(1.0),
            state: Some(PlaybackTransportState::Idle),
            sampled_at_ms: 10_560,
            source: PlaybackSampleSource::NativeInfo,
            expected_rewind: false,
        });
        assert!(!r3.accepted);
        assert_eq!(clk2.snapshot().state, PlaybackTransportState::Playing);
    }

    #[cfg(windows)]
    #[test]
    fn ab_loop_native_survives_seek_and_cross_track_bookmark_is_rejected() {
        use crate::{AppCore, AppCorePaths};

        let dir = tempfile::tempdir().unwrap();
        let wav1 = dir.path().join("loop1.wav");
        let wav2 = dir.path().join("loop2.wav");
        write_rhythmic_wav(&wav1, 10, 48_000);
        write_rhythmic_wav(&wav2, 10, 48_000);

        let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
        app.update_settings(|s| {
            s.watch_library = false;
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
        })
        .unwrap();
        let engine = Arc::new(Engine::new().unwrap());
        app.attach_native_engine(Arc::clone(&engine)).unwrap();
        app.playback()
            .native()
            .unwrap()
            .router
            .apply_output_config(tae::OutputConfig {
                output: tae::OutputBackend::from_wire("bridge-pcm"),
                device_id: "48000/2".into(),
                ..Default::default()
            })
            .unwrap();

        let items = vec![
            QueueInsertItem {
                track_id: "loop-t1".into(),
                snapshot_json: Some(serde_json::json!({ "source": wav1, "duration": 10.0 }).to_string()),
            },
            QueueInsertItem {
                track_id: "loop-t2".into(),
                snapshot_json: Some(serde_json::json!({ "source": wav2, "duration": 10.0 }).to_string()),
            },
        ];
        app.playback()
            .load_tracks(&items, 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();

        // Arm Native A-B loop [2.0, 3.0], then seek to 2.85 and verify native position wraps <= 3.15
        let st0 = app.playback().ab_loop_state();
        let occ1 = st0.occurrence_id.clone().unwrap();
        let st1 = app.playback().set_ab_loop_a(st0.revision, &occ1, Some(2.0)).unwrap();
        let st2 = app.playback().set_ab_loop_b(st1.revision, &occ1, Some(3.0)).unwrap();
        assert_eq!(st2.mode, AbLoopMode::Native);

        app.playback().seek(2.85).unwrap();
        assert_eq!(app.playback().ab_loop_state().mode, AbLoopMode::Native);

        let mut saw_wrap = false;
        let mut last_pos = 2.85_f64;
        for _ in 0..80 {
            let _ = engine.pull_bridge_pcm_timeline(1024, 2, 16_384).unwrap();
            app.playback().tick(now_epoch_ms()).unwrap();
            let info = engine.playback_info().unwrap();
            assert!(
                info.position <= 3.15,
                "native A-B loop blew past B=3.0 after seek: pos={}",
                info.position
            );
            if info.position + 0.2 < last_pos && info.position >= 1.9 {
                saw_wrap = true;
                break;
            }
            last_pos = info.position;
        }
        assert!(saw_wrap, "expected native A-B loop to wrap after seek");

        // Add bookmark on track 1, switch to track 2, verify cross-track jump returns NotFound
        let bm_state = app
            .playback()
            .add_bookmark_at_current(Some("T1 Marker"), Some("loop-t1"), Some(&occ1))
            .unwrap();
        let bm_id = bm_state.items[0].id.clone();

        app.playback().next(false).unwrap();
        let occ2 = app.playback().ab_loop_state().occurrence_id.unwrap();
        let cross_res = app
            .playback()
            .jump_to_bookmark(&bm_id, Some("loop-t2"), Some(&occ2));
        assert!(matches!(cross_res, Err(CoreError::NotFound(_))));

        app.prepare_shutdown().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn automatic_queue_scans_past_100_banned_and_skips_deleted_local_ids() {
        use crate::{AppCore, AppCorePaths};

        let dir = tempfile::tempdir().unwrap();
        let wav_ok = dir.path().join("ok.wav");
        write_rhythmic_wav(&wav_ok, 4, 48_000);
        let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();

        let mut items = Vec::new();
        items.push(QueueInsertItem {
            track_id: "ncm:0".into(),
            snapshot_json: Some(serde_json::json!({ "id": "ncm:0", "source": wav_ok, "duration": 4.0 }).to_string()),
        });
        // Insert 105 banned streaming entries + 1 deleted local_id entry
        for i in 1..=105 {
            let tid = format!("ncm:{i}");
            items.push(QueueInsertItem {
                track_id: tid.clone(),
                snapshot_json: Some(
                    serde_json::json!({ "id": tid, "source": "ncm", "ncmSongId": i, "streamUrl": format!("https://example.com/{i}.mp3"), "duration": 4.0 }).to_string(),
                ),
            });
            app.db()
                .write(|c| {
                    let target_key = twilight_db::personal::build_target_key(
                        "identity",
                        "recording",
                        &format!("rec-ban-over100-{i}"),
                    );
                    c.execute(
                        "INSERT INTO metadata_identity_links (id, entity_id, kind, revision, target_id, state)
                         VALUES (?1, ?2, 'recording', 1, ?3, 'confirmed')",
                        params![
                            format!("link-ban-over100-{i}"),
                            format!("ent-ban-over100-{i}"),
                            format!("rec-ban-over100-{i}")
                        ],
                    )?;
                    c.execute(
                        "INSERT INTO metadata_identity_refs (provider, kind, id_type, value, target_id)
                         VALUES ('ncm', 'recording', 'native', ?1, ?2)",
                        params![i.to_string(), format!("rec-ban-over100-{i}")],
                    )?;
                    c.execute(
                        "INSERT INTO personal_preference_values (target_key, state, revision, updated_at)
                         VALUES (?1, 'ban', 1, 1)",
                        [target_key],
                    )?;
                    Ok(())
                })
                .unwrap();
        }
        // Add a stale deleted local_id (no snapshot_json) right before the eligible tail track
        items.push(QueueInsertItem {
            track_id: "missing-local-row".into(),
            snapshot_json: None,
        });
        items.push(QueueInsertItem {
            track_id: "ncm:999".into(),
            snapshot_json: Some(
                serde_json::json!({ "id": "ncm:999", "source": "ncm", "ncmSongId": 999, "streamUrl": "https://example.com/999.mp3", "duration": 4.0 }).to_string(),
            ),
        });

        let q = twilight_db::queue::create_library_queue(
            app.db(),
            None,
            &items,
            QueueOrder::Original,
            Some(QueuePlayMode::Sequential),
            Some(0),
            "streaming",
            Some(r#"{"providerId":"ncm","personalized":{"key":"fm"}}"#),
        )
        .unwrap();
        app.playback()
            .bind_queue(&q.id, PlaybackOrderMode::Sequential, false, 0.0)
            .unwrap();

        let stepped = app.playback().next(false).unwrap();
        let cur_id = stepped
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .map(|c| c.track_id.as_str());
        assert_eq!(cur_id, Some("ncm:999"));

        app.prepare_shutdown().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn runtime_scene_rules_update_syncs_dsp_orchestrator_on_tick() {
        use crate::{AppCore, AppCorePaths};

        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("scene.wav");
        write_rhythmic_wav(&wav, 6, 48_000);

        let app = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
        app.update_settings(|s| {
            s.watch_library = false;
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
        })
        .unwrap();
        let engine = Arc::new(Engine::new().unwrap());
        app.attach_native_engine(engine).unwrap();

        let item = QueueInsertItem {
            track_id: "sc-1".into(),
            snapshot_json: Some(serde_json::json!({ "source": wav, "duration": 6.0 }).to_string()),
        };
        app.playback()
            .load_tracks(&[item], 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        app.playback().tick(now_epoch_ms()).unwrap();

        // Update dsp_scenes at runtime after startup
        let mut sc = tae::DspScene {
            extra: Default::default(),
            id: "runtime-pcm-scene".into(),
            name: "Runtime PCM".into(),
            priority: 50,
            device_match: None,
            genre_match: None,
            graph: tae::DspGraphConfig::default(),
            equalizer_enabled: Some(true),
            crossfeed_enabled: None,
        };
        sc.set_rules(&tae::DspSceneRule {
            source_kinds: vec!["pcm".into()],
            ..Default::default()
        });
        app.try_update_settings(|s| {
            s.dsp_scenes = vec![sc];
            Ok(())
        })
        .unwrap();

        app.playback().tick(now_epoch_ms()).unwrap();
        assert_eq!(
            app.playback().native().unwrap().dsp.rack_state().scene_id.as_deref(),
            Some("runtime-pcm-scene")
        );

        // Updating the already-active scene's graph with the SAME scene ID must re-apply on next tick.
        let mut sc_updated = app.settings().snapshot().dsp_scenes[0].clone();
        sc_updated.graph.nodes.push(tae::types::DspNode {
            extra: Default::default(),
            id: "lim-updated".into(),
            node_type: tae::types::DspNodeType::Limiter,
            enabled: true,
            bypassed: false,
            params: Default::default(),
            label: None,
        });
        app.try_update_settings(|s| {
            s.dsp_scenes = vec![sc_updated];
            Ok(())
        })
        .unwrap();
        app.playback().tick(now_epoch_ms()).unwrap();
        let rack_after = app.playback().native().unwrap().dsp.rack_state();
        assert_eq!(rack_after.scene_id.as_deref(), Some("runtime-pcm-scene"));
        assert_eq!(rack_after.graph.nodes.len(), 1);
        assert_eq!(rack_after.graph.nodes[0].id, "lim-updated");

        app.prepare_shutdown().unwrap();
    }
}

#[path="playback_cast.rs"]
pub(crate) mod playback_cast;
