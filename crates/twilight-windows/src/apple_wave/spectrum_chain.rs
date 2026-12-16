//! Direct Rust port of `apple-like-waves/web/packages/core/src/spectrum-chain.ts`.

use super::band_layout::BandLayout;
use super::tuning::TuningProfile;

/// Per-band spectrum state machine: normalization, slow envelope, attack boost.
#[derive(Debug, Clone)]
pub struct SpectrumChain {
    pub band_count: usize,
    pub layout: BandLayout,
    pub gain: Vec<f64>,
    pub exponent: Vec<f64>,
    pub punch: Vec<f64>,
    history: [Vec<f64>; 3],
    slow: Vec<f64>,
    pub output: Vec<f64>,
}

impl SpectrumChain {
    pub fn new(_band_count: usize, layout: BandLayout, profile: &TuningProfile) -> Self {
        let n = layout.count().max(1);
        let (gain, exponent, punch) = Self::curves(&layout, profile);
        Self {
            band_count: _band_count,
            layout,
            gain,
            exponent,
            punch,
            history: [vec![0.0; n], vec![0.0; n], vec![0.0; n]],
            slow: vec![0.0; n],
            output: vec![0.0; n],
        }
    }

    fn curves(layout: &BandLayout, profile: &TuningProfile) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
        let centres = layout.centres();
        let gain = centres
            .iter()
            .map(|&f| BandLayout::smooth_cal(&profile.gain, f, &profile.base_edges))
            .collect();
        let exponent = centres
            .iter()
            .map(|&f| BandLayout::smooth_cal(&profile.exponent, f, &profile.base_edges))
            .collect();
        let punch = centres
            .iter()
            .map(|&f| BandLayout::smooth_cal(&profile.punch, f, &profile.base_edges))
            .collect();
        (gain, exponent, punch)
    }

    pub fn update_profile(&mut self, profile: &TuningProfile) {
        let (gain, exponent, punch) = Self::curves(&self.layout, profile);
        self.gain = gain;
        self.exponent = exponent;
        self.punch = punch;
    }

    pub fn step(
        &mut self,
        acc: &[f64],
        dt: f64,
        reactivity: f64,
        noise_gate_scale: f64,
        profile: &TuningProfile,
    ) -> Vec<f64> {
        let n = self.output.len();
        if n == 0 {
            return Vec::new();
        }
        let mut value = vec![0.0f64; n];
        for (i, slot) in value.iter_mut().enumerate() {
            let energy = acc.get(i).copied().unwrap_or(0.0);
            let raw = energy * self.gain[i];
            let powered = raw.max(0.0).powf(self.exponent[i]);
            *slot = powered.clamp(0.0, 1.0);
        }

        let step_dt = dt.clamp(0.001, 0.2);
        let alpha = 1.0 - (-step_dt / profile.slow_tau.max(1e-6)).exp();
        for i in 0..n {
            self.slow[i] += (value[i] - self.slow[i]) * alpha;
        }

        let mut smoothed = vec![0.0f64; n];
        for (k, &weight) in profile.reference_kernel.iter().enumerate() {
            let src = &self.history[k.min(2)];
            for i in 0..n {
                smoothed[i] += weight * src[i];
            }
        }

        let low = profile.deadband_low * noise_gate_scale.max(0.0);
        let high = profile.deadband_high * noise_gate_scale.max(0.0);
        for i in 0..n {
            let rise = (value[i] - smoothed[i]).max(0.0);
            let gate = (1.0 - self.slow[i] / profile.gate_low.max(1e-6)).clamp(0.0, 1.0);
            let amount = (self.punch[i] * gate + profile.punch_base) * reactivity.max(0.0);
            let shape = if high > low {
                ((rise - low) / (high - low)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let out = (value[i] + amount * rise * shape).clamp(0.0, 1.0);
            self.output[i] = (out as f32) as f64;
        }

        self.history[2] = self.history[1].clone();
        self.history[1] = self.history[0].clone();
        self.history[0] = value;
        self.output.clone()
    }

    pub fn reset(&mut self) {
        let n = self.output.len();
        self.history = [vec![0.0; n], vec![0.0; n], vec![0.0; n]];
        self.slow.fill(0.0);
        self.output.fill(0.0);
    }
}
