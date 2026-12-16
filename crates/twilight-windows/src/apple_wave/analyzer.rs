//! Direct Rust port of `apple-like-waves/web/packages/core/src/analyzer.ts`.

use super::band_layout::BandLayout;
use super::fft::RealFft;
use super::ring_buffer::RingBuffer;
use super::spectrum_chain::SpectrumChain;
use super::tuning::TuningProfile;

/// Options matching `SpectrumAnalyzerOptions`.
#[derive(Debug, Clone, Copy)]
pub struct SpectrumAnalyzerOptions {
    pub band_count: usize,
    pub sample_rate: f64,
    pub tuning_profile: TuningProfile,
    pub reactivity: f64,
    pub noise_gate_scale: f64,
    pub input_gain: f64,
}

impl Default for SpectrumAnalyzerOptions {
    fn default() -> Self {
        Self {
            band_count: 6,
            sample_rate: 48_000.0,
            tuning_profile: TuningProfile::default(),
            reactivity: 1.0,
            noise_gate_scale: 1.0,
            input_gain: 1.0,
        }
    }
}

/// High-level spectrum analyzer: 2048-sample ring -> Hann FFT -> band layout
/// -> `SpectrumChain` dynamic shaping.
#[derive(Debug, Clone)]
pub struct SpectrumAnalyzer {
    pub band_count: usize,
    pub sample_rate: f64,
    pub window_size: usize,
    pub reactivity: f64,
    pub noise_gate_scale: f64,
    pub input_gain: f64,
    pub tuning_profile: TuningProfile,
    ring_buffer: RingBuffer,
    fft: RealFft,
    layout: BandLayout,
    base_layout: BandLayout,
    chain: SpectrumChain,
    window_buf: Vec<f32>,
}

impl SpectrumAnalyzer {
    pub fn new(band_count: usize, sample_rate: f64) -> Self {
        Self::with_options(SpectrumAnalyzerOptions {
            band_count,
            sample_rate,
            ..Default::default()
        })
    }

    pub fn with_options(options: SpectrumAnalyzerOptions) -> Self {
        let band_count = options.band_count.max(1);
        let sample_rate = options.sample_rate.max(1.0);
        let tuning_profile = options.tuning_profile;
        let bin_width = sample_rate / 2048.0;
        let base_count = tuning_profile.base_edges.len().saturating_sub(1);
        let base_layout = BandLayout::new(
            tuning_profile.base_edges.to_vec(),
            Some((0..base_count).collect()),
            bin_width,
        );
        let layout = BandLayout::make(
            band_count,
            bin_width,
            &tuning_profile.base_edges,
            tuning_profile.multi_band_low_edge,
        );
        let chain = SpectrumChain::new(band_count, layout.clone(), &tuning_profile);
        Self {
            band_count,
            sample_rate,
            window_size: 2048,
            reactivity: options.reactivity.max(0.0),
            noise_gate_scale: options.noise_gate_scale.max(0.0),
            input_gain: options.input_gain.max(0.0),
            tuning_profile,
            ring_buffer: RingBuffer::new(2048),
            fft: RealFft::new(2048),
            layout,
            base_layout,
            chain,
            window_buf: vec![0.0; 2048],
        }
    }

    /// Pushes mono PCM samples into the circular analysis buffer.
    pub fn push_samples(&mut self, pcm: &[f32]) {
        self.ring_buffer.push(pcm);
    }

    /// Analyzes the latest 2048-sample window and advances the dynamic chain by
    /// `dt` seconds. Returns normalized band values in `[0, 1]`.
    pub fn step(&mut self, dt: f64) -> Vec<f64> {
        self.ring_buffer.copy_latest(&mut self.window_buf);
        let mags = self.fft.compute_magnitudes(&self.window_buf);
        if mags.is_empty() {
            return self.chain.step(
                &vec![0.0; self.band_count],
                dt,
                self.reactivity,
                self.noise_gate_scale,
                &self.tuning_profile,
            );
        }

        let bin_width = self.sample_rate / 2048.0;
        let base_mags = RealFft::bands(&mags, bin_width, &self.base_layout, false);
        let coarse_len = 6.min(base_mags.len());
        let mut coarse = vec![0.0f64; coarse_len];
        for i in 0..coarse_len {
            coarse[i] = base_mags[i] / self.tuning_profile.window_calibration[i];
        }

        let acc;
        if self.band_count <= 6 {
            acc = coarse;
        } else {
            let rows = RealFft::bands(&mags, bin_width, &self.layout, true);
            let weights = self.layout.density_scale();
            let mut values = vec![0.0f64; self.layout.count()];
            for i in 0..self.layout.count() {
                let p = self.layout.parent.get(i).copied().unwrap_or(0).clamp(0, 5);
                let scale = self.tuning_profile.window_calibration[p];
                if self
                    .layout
                    .is_whole_parent_band(i, &self.tuning_profile.base_edges)
                {
                    values[i] = coarse.get(p).copied().unwrap_or(0.0);
                } else {
                    values[i] = (rows.get(i).copied().unwrap_or(0.0)
                        * weights.get(i).copied().unwrap_or(0.0))
                        / scale
                        * self.tuning_profile.sub_band_trim;
                }
            }
            acc = values;
        }

        let mut acc = acc;
        if self.input_gain != 1.0 {
            let g = self.input_gain.max(0.0);
            for value in &mut acc {
                *value *= g;
            }
        }

        self.chain.step(
            &acc,
            dt,
            self.reactivity,
            self.noise_gate_scale,
            &self.tuning_profile,
        )
    }

    pub fn reset(&mut self) {
        self.ring_buffer.reset();
        self.chain.reset();
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    pub fn band_count(&self) -> usize {
        self.band_count
    }

    pub fn recommended_band_count(
        width: f64,
        baseline: usize,
        base_width: f64,
        step: f64,
    ) -> usize {
        if width <= base_width || step <= 0.0 {
            return baseline;
        }
        let extra = ((width - base_width) / step).floor() as i64;
        baseline + extra.max(0) as usize
    }
}
