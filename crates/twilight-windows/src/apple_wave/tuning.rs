//! Direct Rust port of `apple-like-waves/web/packages/core/src/tuning.ts`
//! (`kmgcc/apple-like-waves`, commit 84ba18a0).

/// Default base band edges in Hz shared by the analyzer, band layout and chain.
pub const DEFAULT_BASE_EDGES: [f64; 7] = [20.0, 81.0, 170.0, 527.0, 1500.0, 4500.0, 10000.0];

/// Tuning profile matching `DEFAULT_TUNING_PROFILE` in the reference project.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TuningProfile {
    /// Reference band edges in Hz (6 bands by default).
    pub base_edges: [f64; 7],
    /// Per-band multipliers applied to raw FFT band energy.
    pub gain: [f64; 6],
    /// Power curve applied after gain.
    pub exponent: [f64; 6],
    /// Attack boost applied to rising energy.
    pub punch: [f64; 6],
    /// Weight of the three previous shaped spectra used to detect rises.
    pub reference_kernel: [f64; 3],
    /// Attack amount independent of the noise gate.
    pub punch_base: f64,
    /// Slow-level normalization threshold for the attack gate.
    pub gate_low: f64,
    /// Time constant (seconds) for the slow level.
    pub slow_tau: f64,
    /// Low end of the rise deadband, before `noiseGateScale`.
    pub deadband_low: f64,
    /// High end of the rise deadband, before `noiseGateScale`.
    pub deadband_high: f64,
    /// Lowest adaptive edge for multi-band layouts.
    pub multi_band_low_edge: f64,
    /// Per-parent-band calibration normalizing FFT window energy.
    pub window_calibration: [f64; 6],
    /// Correction for sub-bands carved out of a parent band.
    pub sub_band_trim: f64,
    /// Spring settle duration in seconds when playing.
    pub spring_duration: f64,
    /// Spring damping fraction when playing.
    pub spring_damping: f64,
    /// Capsule width expansion at full energy.
    pub width_expansion: f64,
    /// Spring settle duration in seconds when paused.
    pub pause_duration: f64,
    /// Spring damping fraction when paused.
    pub pause_damping: f64,
}

impl Default for TuningProfile {
    fn default() -> Self {
        Self {
            base_edges: DEFAULT_BASE_EDGES,
            gain: [0.706, 0.706, 0.433, 0.433, 0.339, 0.300],
            exponent: [1.15, 0.85, 0.75, 0.85, 0.70, 0.75],
            punch: [3.45, 2.07, 3.45, 11.5, 1.38, 1.38],
            reference_kernel: [0.5, 0.3, 0.2],
            punch_base: 1.05,
            gate_low: 0.35,
            slow_tau: 0.8,
            deadband_low: 0.01,
            deadband_high: 0.06,
            multi_band_low_edge: 40.0,
            window_calibration: [1.828, 1.765, 1.324, 1.351, 1.369, 1.424],
            sub_band_trim: 0.85,
            spring_duration: 0.325,
            spring_damping: 0.83,
            width_expansion: 0.145,
            pause_duration: 0.60,
            pause_damping: 1.0,
        }
    }
}

impl TuningProfile {
    pub const fn default_profile() -> Self {
        Self {
            base_edges: DEFAULT_BASE_EDGES,
            gain: [0.706, 0.706, 0.433, 0.433, 0.339, 0.300],
            exponent: [1.15, 0.85, 0.75, 0.85, 0.70, 0.75],
            punch: [3.45, 2.07, 3.45, 11.5, 1.38, 1.38],
            reference_kernel: [0.5, 0.3, 0.2],
            punch_base: 1.05,
            gate_low: 0.35,
            slow_tau: 0.8,
            deadband_low: 0.01,
            deadband_high: 0.06,
            multi_band_low_edge: 40.0,
            window_calibration: [1.828, 1.765, 1.324, 1.351, 1.369, 1.424],
            sub_band_trim: 0.85,
            spring_duration: 0.325,
            spring_damping: 0.83,
            width_expansion: 0.145,
            pause_duration: 0.60,
            pause_damping: 1.0,
        }
    }
}
