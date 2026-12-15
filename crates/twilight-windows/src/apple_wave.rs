//! Apple-like audio-reactive capsule visualizer used by the Dynamic Island.
//!
//! This module is a direct, file-by-file Rust port of
//! `kmgcc/apple-like-waves` (commit 84ba18a0):
//!
//! - `web/packages/core/src/{tuning,ring-buffer,band-layout,fft,spectrum-chain,analyzer}.ts`
//! - `web/packages/canvas/src/{geometry,spring}.ts`
//!
//! The analyzer consumes the same raw 2048-sample mono PCM window as the
//! reference WebAudio bridge (`fftSize = 2048`) and reproduces the reference
//! `RealFFT -> BandLayout -> SpectrumChain -> CapsuleSpringFollower ->
//! CapsuleMetrics` pipeline. The golden-vector tests under
//! `tests/fixtures/apple_wave` mirror the reference cross-platform parity test.

pub mod analyzer;
pub mod band_layout;
pub mod fft;
pub mod geometry;
pub mod ring_buffer;
pub mod spectrum_chain;
pub mod spring;
pub mod tuning;

pub use analyzer::{SpectrumAnalyzer, SpectrumAnalyzerOptions};
pub use band_layout::BandLayout;
pub use fft::RealFft;
pub use geometry::{CapsuleMetrics, CapsuleRect};
pub use ring_buffer::RingBuffer;
pub use spectrum_chain::SpectrumChain;
pub use spring::{CapsuleSpringFollower, CapsuleSpringSolver};
pub use tuning::{TuningProfile, DEFAULT_BASE_EDGES};

pub const APPLE_WAVE_BAND_COUNT: usize = 6;

const POSITION_EPSILON: f64 = 0.0008;
const VELOCITY_EPSILON: f64 = 0.0016;

/// Render-side state of the reference visualizer: stores the analyzer's latest
/// normalized targets and advances the reference spring follower. Mirrors the
/// fields of `AppleLikeWaveRenderer` in `renderer.ts`.
#[derive(Debug, Clone)]
pub struct AppleWaveVisualizer {
    latest: [f64; APPLE_WAVE_BAND_COUNT],
    follower: CapsuleSpringFollower,
    play_solver: CapsuleSpringSolver,
    pause_solver: CapsuleSpringSolver,
    was_playing: Option<bool>,
}

impl Default for AppleWaveVisualizer {
    fn default() -> Self {
        let profile = TuningProfile::default();
        let play_solver =
            CapsuleSpringSolver::from_duration(profile.spring_duration, profile.spring_damping);
        let pause_solver =
            CapsuleSpringSolver::from_duration(profile.pause_duration, profile.pause_damping);
        Self {
            latest: [0.0; APPLE_WAVE_BAND_COUNT],
            follower: CapsuleSpringFollower::new(APPLE_WAVE_BAND_COUNT, play_solver),
            play_solver,
            pause_solver,
            was_playing: None,
        }
    }
}

impl AppleWaveVisualizer {
    /// Stores the latest normalized analyzer outputs; returns true when any
    /// target changed.
    pub fn set_band_energies(&mut self, energies: &[f32]) -> bool {
        let mut changed = false;
        for i in 0..APPLE_WAVE_BAND_COUNT {
            let raw = energies.get(i).copied().unwrap_or(0.0) as f64;
            let next = if raw.is_finite() { raw.max(0.0) } else { 0.0 };
            changed |= (self.latest[i] - next).abs() > f64::EPSILON;
            self.latest[i] = next;
        }
        changed
    }

    /// Advances one frame exactly like `renderer.render(targets, dt, isPlaying)`.
    /// Returns true while the spring is still visibly moving.
    pub fn tick(&mut self, dt_sec: f32, playing: bool) -> bool {
        if self.was_playing != Some(playing) {
            self.was_playing = Some(playing);
            self.follower.solver = if playing {
                self.play_solver
            } else {
                self.pause_solver
            };
        }
        let zeros = [0.0f64; APPLE_WAVE_BAND_COUNT];
        let targets: &[f64] = if playing { &self.latest } else { &zeros };
        self.follower.step(targets, dt_sec as f64);
        !self.follower.is_settled(targets, POSITION_EPSILON, VELOCITY_EPSILON)
    }

    pub fn positions(&self) -> [f64; APPLE_WAVE_BAND_COUNT] {
        let mut out = [0.0f64; APPLE_WAVE_BAND_COUNT];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.follower.positions.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        }
        out
    }

    pub fn is_settled(&self, playing: bool) -> bool {
        let zeros = [0.0f64; APPLE_WAVE_BAND_COUNT];
        let targets: &[f64] = if playing { &self.latest } else { &zeros };
        self.follower
            .is_settled(targets, POSITION_EPSILON, VELOCITY_EPSILON)
    }

    pub fn reset(&mut self) {
        self.latest = [0.0; APPLE_WAVE_BAND_COUNT];
        self.follower.reset(0.0);
        self.was_playing = None;
    }
}

fn linear_from_normalized_db(normalized: f32) -> f32 {
    if !normalized.is_finite() {
        return 0.0;
    }
    let value = normalized.clamp(0.0, 1.0);
    10.0f32.powf((value * 100.0 - 90.0) / 20.0)
}

/// Fallback only for Analyzer mode, where TAE exposes its 140 interpolated log
/// bars instead of raw PCM. The default Island presentation uses the faithful
/// `SpectrumAnalyzer` on raw 2048-sample oscilloscope data instead.
pub fn band_energies_from_visualizer_bars(bars: &[f32], sample_rate: u32) -> [f32; 6] {
    let profile = TuningProfile::default();
    let edges = profile.base_edges;
    let mut out = [0.0f32; 6];
    if bars.is_empty() || sample_rate == 0 {
        return out;
    }
    let ratio = ((sample_rate as f32 * 0.5).clamp(20.0, 20000.0) / 20.0).ln();
    let denominator = (bars.len().saturating_sub(1)).max(1) as f32;
    for (index, &normalized) in bars.iter().enumerate() {
        let frequency = 20.0 * (ratio * (index as f32 / denominator)).exp() as f32;
        if (frequency as f64) < edges[0] || (frequency as f64) > edges[6] {
            continue;
        }
        let band = (0..6)
            .find(|&b| (frequency as f64) >= edges[b] && (frequency as f64) < edges[b + 1])
            .unwrap_or(5);
        out[band] += linear_from_normalized_db(normalized);
    }
    let k_factor = 2.0 * (8.0f64 / 3.0).sqrt() as f32;
    for i in 0..6 {
        out[i] *= 2.0 * k_factor / profile.window_calibration[i] as f32;
        if !out[i].is_finite() {
            out[i] = 0.0;
        }
    }
    out
}

/// Default centered metrics for a six-bar island wave filling `width × height`.
/// The dimensions match the reference renderer defaults: bar width = 4/39 of
/// the wave width, gap = 3/39, max height ratio 0.9, width expansion 0.145.
pub fn island_capsule_metrics(width: f32, height: f32) -> CapsuleMetrics {
    let width = width as f64;
    let height = height as f64;
    let bar_width = width * 4.0 / 39.0;
    let spacing = width * 3.0 / 39.0;
    CapsuleMetrics::centered(
        width,
        height,
        APPLE_WAVE_BAND_COUNT,
        bar_width,
        spacing,
        0.9,
        TuningProfile::default().width_expansion,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_moves_toward_targets_and_settles() {
        let mut follower =
            CapsuleSpringFollower::new(6, CapsuleSpringSolver::from_duration(0.325, 0.83));
        let targets = [1.0f64; 6];
        for _ in 0..600 {
            follower.step(&targets, 1.0 / 60.0);
        }
        assert!(follower.is_settled(&targets, 0.0008, 0.0016));
        assert!((follower.positions[0] - 1.0).abs() < 0.01);
    }

    #[test]
    fn capsule_frames_stay_inside_their_bounds() {
        let metrics = island_capsule_metrics(27.5, 30.0);
        let edge_slack = 27.5 * 0.145 * 0.5 + 0.01;
        for index in 0..6 {
            for value in [0.0f64, 0.5, 1.0] {
                let frame = metrics.frame(index, value);
                assert!(frame.x >= -edge_slack && frame.x + frame.width <= 27.5 + edge_slack);
                assert!(frame.y >= -0.001 && frame.y + frame.height <= 30.001);
                assert!((frame.corner_radius - frame.width * 0.5).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn visualizer_fallback_finds_low_mid_bars() {
        let mut bars = [0.0f32; 140];
        bars[60] = 0.85;
        let energies = band_energies_from_visualizer_bars(&bars, 48_000);
        assert!(energies.iter().any(|value| *value > 0.1), "{energies:?}");
    }

    #[test]
    fn renderer_toggles_play_and_pause_solvers_like_reference() {
        let mut visualizer = AppleWaveVisualizer::default();
        visualizer.set_band_energies(&[1.0; 6]);
        for _ in 0..120 {
            visualizer.tick(1.0 / 60.0, true);
        }
        assert!(visualizer.positions()[0] > 0.9);
        for _ in 0..300 {
            visualizer.tick(1.0 / 60.0, false);
        }
        assert!(visualizer.positions()[0] < 0.01);
    }
}
