//! Audio Bridge clock synchronization, WASAPI/device drift estimation, and closed-loop PI resampling.
//!
//! Direct Rust parity implementation of `src/shared/audioBridgeClock.ts` and
//! `src/shared/audioBridgeSync.ts`.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Maximum 4-timestamp RTT probe history samples retained for clock synchronization.
pub const BRIDGE_CLOCK_MAX_SAMPLES: usize = 32;
/// Rolling time window (ms) over which network clock probe samples are evaluated.
pub const BRIDGE_CLOCK_WINDOW_MS: f64 = 5_000.0;
/// Maximum hardware `IAudioClock` points retained for drift regression.
pub const BRIDGE_CLOCK_DRIFT_SAMPLES: usize = 512;
/// Rolling time window (ms) for device clock vs core clock linear drift regression.
pub const BRIDGE_CLOCK_DRIFT_WINDOW_MS: f64 = 60_000.0;
/// Reject any round-trip exchange slower than 250 ms as a network stall.
pub const BRIDGE_CLOCK_MAX_RTT_MS: f64 = 250.0;
/// Envelope inclusion band above the lowest observed RTT (`best.rtt + 0.1 ms`).
pub const BRIDGE_CLOCK_ENVELOPE_MAX_SPREAD_MS: f64 = 0.1;
/// Minimum low-RTT envelope samples before emitting a fitted offset.
pub const BRIDGE_CLOCK_MIN_ENVELOPE_SAMPLES: usize = 8;
/// Minimum span (ms) across low-RTT envelope samples before OLS fitting activates.
pub const BRIDGE_CLOCK_MIN_ENVELOPE_SPAN_MS: f64 = 2_000.0;
/// Relative position jump threshold (2%) triggering hardware clock drift history reset.
pub const BRIDGE_CLOCK_DRIFT_JUMP_THRESHOLD: f64 = 0.02;

/// Closed-loop PI phase error re-arm ceiling minimum (ms).
pub const BRIDGE_SYNC_REARM_MIN_MS: f64 = 40.0;
/// Closed-loop PI low-pass time constant (seconds).
pub const BRIDGE_SYNC_LPF_TAU_S: f64 = 1.5;
/// Proportional gain `1000 / 8 = 125.0 ppm/ms`.
pub const BRIDGE_SYNC_KP: f64 = 1000.0 / 8.0;
/// Integral gain `1000 / 320 = 3.125 ppm/(ms*s)`.
pub const BRIDGE_SYNC_KI: f64 = 1000.0 / 320.0;
/// Adaptive rate correction ceiling in PPM.
pub const BRIDGE_SYNC_MAX_PPM: f64 = 1000.0;
/// Adaptive rate slew limit in PPM/second.
pub const BRIDGE_SYNC_MAX_SLEW_PPM_PER_S: f64 = 40.0;
/// Correction deadzone (within `±0.5 ppm`, command `0.0`).
pub const BRIDGE_SYNC_DEADZONE_PPM: f64 = 0.5;
/// Maximum valid continuous device drift rate reported by diagnostics (PPM).
pub const BRIDGE_SYNC_MAX_VALID_DRIFT_PPM: f64 = 10_000.0;

/// Four-timestamp NTP-style Bridge round-trip exchange sample.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeClockSample {
    pub core_send_ms: f64,
    pub receiver_recv_ms: f64,
    pub receiver_send_ms: f64,
    pub core_recv_ms: f64,
}

/// Evaluated NTP exchange sample stored in `BridgeClockMonitor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeClockExchange {
    pub rtt_ms: f64,
    pub offset_ms: f64,
    pub half_rtt_ms: f64,
    pub uncertainty_ms: f64,
    pub core_midpoint_ms: f64,
    pub receiver_midpoint_ms: f64,
    pub core_recv_ms: f64,
}

/// Hardware device clock measurement matching `BridgeReceiver.cpp` & `audioBridge.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BridgeOutputClock {
    #[serde(default)]
    pub supported: bool,
    #[serde(default)]
    pub valid: bool,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub stream_generation: u64,
    #[serde(default)]
    pub epoch: u64,
    #[serde(default)]
    pub position_frames: u64,
    #[serde(default)]
    pub sampled_at_ms: f64,
    #[serde(default)]
    pub read_at_ms: f64,
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub callback_requested_frames: u64,
}

impl BridgeOutputClock {
    /// Converts `position_frames` into elapsed media milliseconds at `sample_rate`.
    #[must_use]
    pub fn frame_time_ms(&self) -> f64 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        self.position_frames as f64 * 1_000.0 / f64::from(self.sample_rate)
    }
}

/// External clock telemetry status matching `BridgeClockStatus` in `audioBridgeClock.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeClockStatus {
    pub valid: bool,
    pub locked: bool,
    pub rtt_ms: f64,
    pub offset_ms: f64,
    pub uncertainty_ms: f64,
    pub drift_ppm: f64,
    pub drift_resets: u64,
    pub sample_count: usize,
    pub updated_at_ms: f64,
}

/// Closed-loop PI phase and rate telemetry matching `BridgeSyncStatus` in `audioBridgeSync.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeSyncStatus {
    pub active: bool,
    pub locked: bool,
    pub phase_error_ms: f64,
    pub filtered_phase_error_ms: f64,
    pub integral_ms_s: f64,
    pub commanded_ppm: f64,
    pub effective_ppm: f64,
    pub observation_uncertainty_ms: f64,
    pub deadband_ms: f64,
    pub sample_rate: u32,
    pub reset_count: u64,
    pub updated_at_ms: f64,
}

/// State carried seamlessly across gapless track boundaries without losing lock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeSyncSeed {
    pub filtered_phase_error_ms: f64,
    pub integral_ms_s: f64,
    pub last_commanded_ppm: f64,
    pub last_correction_at_ms: f64,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, Copy)]
struct DriftPoint {
    core_time_ms: f64,
    error_ms: f64,
}

/// Tracks 4-timestamp network exchanges (low-RTT OLS envelope) and device hardware clock drift.
#[derive(Debug, Default, Clone)]
pub struct BridgeClockMonitor {
    samples: VecDeque<BridgeClockExchange>,
    drift_points: VecDeque<DriftPoint>,
    last_epoch: Option<u64>,
    last_device_frame_time_ms: Option<f64>,
    last_device_host_ms: Option<f64>,
    best_rtt_ms: f64,
    latest_offset_ms: f64,
    fitted_offset_ms: Option<f64>,
    uncertainty_ms: f64,
    drift_ppm: f64,
    drift_resets: u64,
    updated_at_ms: f64,
    locked: bool,
}

impl BridgeClockMonitor {
    /// Creates a new unlocked clock monitor.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears all collected probe and device drift samples.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Ingests one 4-timestamp probe exchange and updates offset, uncertainty, and lock status.
    ///
    /// Returns `None` if timestamps are invalid/non-monotonic or RTT exceeds 250 ms.
    pub fn record_exchange(&mut self, sample: BridgeClockSample) -> Option<BridgeClockExchange> {
        let vals = [
            sample.core_send_ms,
            sample.receiver_recv_ms,
            sample.receiver_send_ms,
            sample.core_recv_ms,
        ];
        if vals.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let client_span = sample.core_recv_ms - sample.core_send_ms;
        let server_span = sample.receiver_send_ms - sample.receiver_recv_ms;
        if client_span < 0.0 || server_span < 0.0 {
            return None;
        }
        let rtt_ms = (client_span - server_span).max(0.0);
        if rtt_ms > BRIDGE_CLOCK_MAX_RTT_MS {
            return None;
        }
        let offset_ms = ((sample.receiver_recv_ms - sample.core_send_ms)
            + (sample.receiver_send_ms - sample.core_recv_ms))
            * 0.5;
        let half_rtt_ms = rtt_ms * 0.5;
        let core_midpoint_ms = (sample.core_send_ms + sample.core_recv_ms) * 0.5;
        let receiver_midpoint_ms = (sample.receiver_recv_ms + sample.receiver_send_ms) * 0.5;

        let exchange = BridgeClockExchange {
            rtt_ms,
            offset_ms,
            half_rtt_ms,
            uncertainty_ms: half_rtt_ms,
            core_midpoint_ms,
            receiver_midpoint_ms,
            core_recv_ms: sample.core_recv_ms,
        };

        self.samples.push_back(exchange);
        let cutoff = sample.core_recv_ms - BRIDGE_CLOCK_WINDOW_MS;
        while self.samples.len() > BRIDGE_CLOCK_MAX_SAMPLES
            || self
                .samples
                .front()
                .is_some_and(|front| front.core_recv_ms < cutoff)
        {
            self.samples.pop_front();
        }

        self.recompute_offset();
        self.updated_at_ms = sample.core_recv_ms;
        Some(exchange)
    }

    fn recompute_offset(&mut self) {
        let Some(best) = self
            .samples
            .iter()
            .min_by(|a, b| a.rtt_ms.total_cmp(&b.rtt_ms))
            .copied()
        else {
            self.locked = false;
            return;
        };

        self.best_rtt_ms = best.rtt_ms;
        self.latest_offset_ms = best.offset_ms;
        self.uncertainty_ms = best.half_rtt_ms;

        // Gather samples inside the low-RTT envelope [best.rtt_ms .. best.rtt_ms + 0.1 ms].
        let ceil_rtt = best.rtt_ms + BRIDGE_CLOCK_ENVELOPE_MAX_SPREAD_MS;
        let envelope: Vec<BridgeClockExchange> = self
            .samples
            .iter()
            .copied()
            .filter(|s| s.rtt_ms <= ceil_rtt)
            .collect();

        if envelope.len() >= BRIDGE_CLOCK_MIN_ENVELOPE_SAMPLES {
            let t0 = envelope.first().map_or(0.0, |s| s.core_midpoint_ms);
            let span = envelope.last().map_or(0.0, |s| s.core_midpoint_ms - t0);
            if span >= BRIDGE_CLOCK_MIN_ENVELOPE_SPAN_MS {
                if let Some((intercept, slope)) = ols_fit_points(
                    envelope
                        .iter()
                        .map(|s| (s.core_midpoint_ms - t0, s.offset_ms)),
                ) {
                    let latest_x = envelope.last().map_or(0.0, |s| s.core_midpoint_ms - t0);
                    self.fitted_offset_ms = Some(intercept + slope * latest_x);
                    let max_resid = envelope
                        .iter()
                        .map(|s| {
                            let x = s.core_midpoint_ms - t0;
                            (s.offset_ms - (intercept + slope * x)).abs()
                        })
                        .fold(0.0_f64, f64::max);
                    self.uncertainty_ms = (best.half_rtt_ms + max_resid).max(best.half_rtt_ms);
                    self.locked = true;
                    return;
                }
            }
        }

        // Fall back to lowest-RTT offset while envelope stabilizes (>= 1 sample gives usable sync).
        self.fitted_offset_ms = Some(best.offset_ms);
        self.locked = self.samples.len() >= 2;
    }

    /// Records a hardware `BridgeOutputClock` snapshot and updates the WASAPI/device drift (PPM).
    ///
    /// Rejects discontinuities exceeding `> 2%` elapsed position mismatch and resets the drift window.
    pub fn record_device_clock(&mut self, clock: &BridgeOutputClock) {
        if !clock.valid || !clock.running || clock.sample_rate == 0 {
            return;
        }
        let frame_time_ms = clock.frame_time_ms();
        if !clock.sampled_at_ms.is_finite() || !frame_time_ms.is_finite() {
            return;
        }
        let Some(core_time_ms) = self.receiver_to_core_ms(clock.sampled_at_ms) else {
            return;
        };

        if let Some(prev_epoch) = self.last_epoch {
            if prev_epoch != clock.epoch {
                self.drift_points.clear();
                self.drift_resets = self.drift_resets.saturating_add(1);
            }
        }
        self.last_epoch = Some(clock.epoch);

        if let (Some(prev_frame_ms), Some(prev_sampled_ms)) =
            (self.last_device_frame_time_ms, self.last_device_host_ms)
        {
            let dt_host = clock.sampled_at_ms - prev_sampled_ms;
            let dt_frame = frame_time_ms - prev_frame_ms;
            if dt_host > 1.0 && dt_frame >= 0.0 {
                let rel_err = (dt_frame - dt_host).abs() / dt_host;
                if rel_err > BRIDGE_CLOCK_DRIFT_JUMP_THRESHOLD {
                    self.drift_points.clear();
                    self.drift_resets = self.drift_resets.saturating_add(1);
                    self.last_device_frame_time_ms = Some(frame_time_ms);
                    self.last_device_host_ms = Some(clock.sampled_at_ms);
                    return;
                }
            }
        }

        self.last_device_frame_time_ms = Some(frame_time_ms);
        self.last_device_host_ms = Some(clock.sampled_at_ms);

        // Relative elapsed time drift error (ms) between device frame counter and receiver clock.
        let rel_error_ms = frame_time_ms - clock.sampled_at_ms;

        self.drift_points.push_back(DriftPoint {
            core_time_ms,
            error_ms: rel_error_ms,
        });
        let cutoff = core_time_ms - BRIDGE_CLOCK_DRIFT_WINDOW_MS;
        while self.drift_points.len() > BRIDGE_CLOCK_DRIFT_SAMPLES
            || self
                .drift_points
                .front()
                .is_some_and(|front| front.core_time_ms < cutoff)
        {
            self.drift_points.pop_front();
        }

        if self.drift_points.len() >= 4 {
            let t0 = self.drift_points[0].core_time_ms;
            let span = self
                .drift_points
                .back()
                .map_or(0.0, |b| b.core_time_ms - t0);
            if span >= 1_000.0 {
                if let Some((_, slope_ms_per_ms)) = ols_fit_points(
                    self.drift_points
                        .iter()
                        .map(|p| (p.core_time_ms - t0, p.error_ms)),
                ) {
                    let ppm = slope_ms_per_ms * 1_000_000.0;
                    if ppm.is_finite() && ppm.abs() <= BRIDGE_SYNC_MAX_VALID_DRIFT_PPM {
                        self.drift_ppm = ppm;
                    }
                }
            }
        }
    }

    /// Converts a Core monotonic timestamp (ms) into receiver clock time (ms).
    #[must_use]
    pub fn core_to_receiver_ms(&self, core_ms: f64) -> Option<f64> {
        let offset = self.fitted_offset_ms?;
        Some(core_ms + offset)
    }

    /// Converts a receiver clock timestamp (ms) into Core monotonic time (ms).
    #[must_use]
    pub fn receiver_to_core_ms(&self, receiver_ms: f64) -> Option<f64> {
        let offset = self.fitted_offset_ms?;
        Some(receiver_ms - offset)
    }

    /// Estimates the Core presentation phase time (ms) corresponding to a receiver `BridgeOutputClock`
    /// plus `presented_media_frames`.
    #[must_use]
    pub fn presentation_core_ms(
        &self,
        clock: &BridgeOutputClock,
        device_start_at_ms: f64,
        presented_media_frames: f64,
    ) -> Option<f64> {
        if !clock.valid || clock.sample_rate == 0 {
            return None;
        }
        let receiver_audio_ms =
            device_start_at_ms + presented_media_frames * 1_000.0 / f64::from(clock.sample_rate);
        self.receiver_to_core_ms(receiver_audio_ms)
    }

    /// Current estimated device-vs-Core drift in PPM (`deviceCoreDriftPpm`).
    #[must_use]
    pub fn device_core_drift_ppm(&self) -> f64 {
        self.drift_ppm
    }

    /// Current estimated clock synchronization uncertainty in milliseconds.
    #[must_use]
    pub fn uncertainty_ms(&self) -> f64 {
        self.uncertainty_ms
    }

    /// Returns serializable telemetry snapshot.
    #[must_use]
    pub fn status(&self) -> BridgeClockStatus {
        BridgeClockStatus {
            valid: self.fitted_offset_ms.is_some(),
            locked: self.locked,
            rtt_ms: self.best_rtt_ms,
            offset_ms: self.fitted_offset_ms.unwrap_or(self.latest_offset_ms),
            uncertainty_ms: self.uncertainty_ms,
            drift_ppm: self.drift_ppm,
            drift_resets: self.drift_resets,
            sample_count: self.samples.len(),
            updated_at_ms: self.updated_at_ms,
        }
    }
}

/// Output action produced by `BridgeTimelineController::update`.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncCorrectionAction {
    /// Hold steady; no rate change needed.
    Hold { commanded_ppm: f64 },
    /// Apply adaptive resampler rate correction in PPM (`[-1000, 1000]`).
    ApplyPpm { ppm: f64 },
    /// Phase error exceeded `max(40 ms, 4 * uncertainty)` and requires timed re-arm.
    RearmRequired { phase_error_ms: f64, limit_ms: f64 },
}

/// Closed-loop PI phase controller driving Bridge adaptive resamplers (`audioBridgeSync.ts`).
#[derive(Debug, Clone)]
pub struct BridgeTimelineController {
    filtered_phase_error_ms: f64,
    integral_ms_s: f64,
    last_commanded_ppm: f64,
    last_update_ms: Option<f64>,
    sample_rate: u32,
    locked: bool,
    reset_count: u64,
    latest_phase_error_ms: f64,
    latest_uncertainty_ms: f64,
    latest_deadband_ms: f64,
}

impl Default for BridgeTimelineController {
    fn default() -> Self {
        Self::new(48_000)
    }
}

impl BridgeTimelineController {
    /// Initializes a controller for the specified stream sample rate.
    #[must_use]
    pub fn new(sample_rate: u32) -> Self {
        Self {
            filtered_phase_error_ms: 0.0,
            integral_ms_s: 0.0,
            last_commanded_ppm: 0.0,
            last_update_ms: None,
            sample_rate: sample_rate.max(44_100),
            locked: false,
            reset_count: 0,
            latest_phase_error_ms: 0.0,
            latest_uncertainty_ms: 0.0,
            latest_deadband_ms: 0.0,
        }
    }

    /// Re-initializes the controller when starting from a track cut or re-arm.
    pub fn reset(&mut self, sample_rate: u32) {
        self.filtered_phase_error_ms = 0.0;
        self.integral_ms_s = 0.0;
        self.last_commanded_ppm = 0.0;
        self.last_update_ms = None;
        self.sample_rate = sample_rate.max(44_100);
        self.locked = false;
        self.reset_count = self.reset_count.saturating_add(1);
    }

    /// Restores filter/integrator seed state across continuous gapless transitions.
    pub fn import_seed(&mut self, seed: &BridgeSyncSeed) {
        self.filtered_phase_error_ms = seed.filtered_phase_error_ms;
        self.integral_ms_s = seed.integral_ms_s;
        self.last_commanded_ppm = seed.last_commanded_ppm;
        self.last_update_ms = if seed.last_correction_at_ms > 0.0 {
            Some(seed.last_correction_at_ms)
        } else {
            None
        };
        if seed.sample_rate > 0 {
            self.sample_rate = seed.sample_rate;
        }
        self.locked = true;
    }

    /// Exports filter/integrator state for transfer to the next track segment.
    #[must_use]
    pub fn export_seed(&self) -> BridgeSyncSeed {
        BridgeSyncSeed {
            filtered_phase_error_ms: self.filtered_phase_error_ms,
            integral_ms_s: self.integral_ms_s,
            last_commanded_ppm: self.last_commanded_ppm,
            last_correction_at_ms: self.last_update_ms.unwrap_or(0.0),
            sample_rate: self.sample_rate,
        }
    }

    /// Computes one closed-loop control step given raw phase error (`target_ms - actual_ms`),
    /// clock uncertainty (ms), sample rate, and current monotonic timestamp (ms).
    pub fn update(
        &mut self,
        phase_error_ms: f64,
        uncertainty_ms: f64,
        sample_rate: u32,
        now_ms: f64,
    ) -> SyncCorrectionAction {
        if sample_rate > 0 {
            self.sample_rate = sample_rate;
        }
        let unc = uncertainty_ms.max(0.0);
        let deadband_ms = unc + 1_000.0 / f64::from(self.sample_rate);
        self.latest_phase_error_ms = phase_error_ms;
        self.latest_uncertainty_ms = unc;
        self.latest_deadband_ms = deadband_ms;

        // Guard: large phase jump exceeds re-arm threshold max(40ms, 4 * uncertainty).
        let rearm_limit = BRIDGE_SYNC_REARM_MIN_MS.max(4.0 * unc);
        if phase_error_ms.abs() > rearm_limit {
            self.reset(self.sample_rate);
            self.latest_phase_error_ms = phase_error_ms;
            self.latest_uncertainty_ms = unc;
            self.latest_deadband_ms = deadband_ms;
            return SyncCorrectionAction::RearmRequired {
                phase_error_ms,
                limit_ms: rearm_limit,
            };
        }

        let dt_s = match self.last_update_ms {
            Some(prev) if now_ms > prev => ((now_ms - prev) / 1_000.0).clamp(0.001, 2.0),
            _ => 0.1,
        };
        self.last_update_ms = Some(now_ms);

        // Exponential LPF with tau = 1.5s: alpha = dt / (tau + dt)
        let alpha = dt_s / (BRIDGE_SYNC_LPF_TAU_S + dt_s);
        if !self.locked && self.filtered_phase_error_ms == 0.0 {
            self.filtered_phase_error_ms = phase_error_ms;
        } else {
            self.filtered_phase_error_ms += alpha * (phase_error_ms - self.filtered_phase_error_ms);
        }

        // Deadband around measurement uncertainty + 1 sample period.
        let effective_err = if self.filtered_phase_error_ms.abs() <= deadband_ms {
            0.0
        } else if self.filtered_phase_error_ms > 0.0 {
            self.filtered_phase_error_ms - deadband_ms
        } else {
            self.filtered_phase_error_ms + deadband_ms
        };

        // Anti-windup conditional integration.
        let candidate_integral = self.integral_ms_s + effective_err * dt_s;
        let unclamped = BRIDGE_SYNC_KP * effective_err + BRIDGE_SYNC_KI * candidate_integral;
        let saturated_same_dir =
            unclamped.abs() > BRIDGE_SYNC_MAX_PPM && (unclamped * effective_err) > 0.0;
        if !saturated_same_dir {
            let max_integral = BRIDGE_SYNC_MAX_PPM / BRIDGE_SYNC_KI;
            self.integral_ms_s = candidate_integral.clamp(-max_integral, max_integral);
        }

        let mut raw_ppm = (BRIDGE_SYNC_KP * effective_err + BRIDGE_SYNC_KI * self.integral_ms_s)
            .clamp(-BRIDGE_SYNC_MAX_PPM, BRIDGE_SYNC_MAX_PPM);

        if raw_ppm.abs() < BRIDGE_SYNC_DEADZONE_PPM {
            raw_ppm = 0.0;
        }

        // Slew-rate limiter: ±40 ppm/s.
        let max_delta = BRIDGE_SYNC_MAX_SLEW_PPM_PER_S * dt_s;
        let bounded = raw_ppm.clamp(
            self.last_commanded_ppm - max_delta,
            self.last_commanded_ppm + max_delta,
        );
        let final_ppm = bounded.clamp(-BRIDGE_SYNC_MAX_PPM, BRIDGE_SYNC_MAX_PPM);
        self.locked = self.filtered_phase_error_ms.abs() <= deadband_ms * 2.0 + 2.0;

        if (final_ppm - self.last_commanded_ppm).abs() < 1e-6 {
            SyncCorrectionAction::Hold {
                commanded_ppm: self.last_commanded_ppm,
            }
        } else {
            self.last_commanded_ppm = final_ppm;
            SyncCorrectionAction::ApplyPpm { ppm: final_ppm }
        }
    }

    /// Returns the controller's diagnostic status snapshot.
    #[must_use]
    pub fn status(&self, active: bool, effective_ppm: f64) -> BridgeSyncStatus {
        BridgeSyncStatus {
            active,
            locked: self.locked,
            phase_error_ms: self.latest_phase_error_ms,
            filtered_phase_error_ms: self.filtered_phase_error_ms,
            integral_ms_s: self.integral_ms_s,
            commanded_ppm: self.last_commanded_ppm,
            effective_ppm,
            observation_uncertainty_ms: self.latest_uncertainty_ms,
            deadband_ms: self.latest_deadband_ms,
            sample_rate: self.sample_rate,
            reset_count: self.reset_count,
            updated_at_ms: self.last_update_ms.unwrap_or(0.0),
        }
    }
}

/// Ordinary least squares linear regression `(intercept, slope)` over `(x, y)` pairs.
pub(crate) fn ols_fit_points<I>(iter: I) -> Option<(f64, f64)>
where
    I: IntoIterator<Item = (f64, f64)>,
{
    let mut n = 0.0_f64;
    let mut sum_x = 0.0_f64;
    let mut sum_y = 0.0_f64;
    let mut sum_xx = 0.0_f64;
    let mut sum_xy = 0.0_f64;
    for (x, y) in iter {
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        n += 1.0;
        sum_x += x;
        sum_y += y;
        sum_xx += x * x;
        sum_xy += x * y;
    }
    if n < 2.0 {
        return None;
    }
    let denom = n * sum_xx - sum_x * sum_x;
    if denom.abs() < 1e-12 {
        return None;
    }
    let slope = (n * sum_xy - sum_x * sum_y) / denom;
    let intercept = (sum_y - slope * sum_x) / n;
    Some((intercept, slope))
}
