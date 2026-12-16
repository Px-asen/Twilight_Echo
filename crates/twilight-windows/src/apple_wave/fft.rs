//! Direct Rust port of `apple-like-waves/web/packages/core/src/fft.ts`.

use super::band_layout::BandLayout;

/// Hann-windowed Cooley-Tukey radix-2 real FFT with reference scaling.
#[derive(Debug, Clone)]
pub struct RealFft {
    fft_size: usize,
    half_size: usize,
    window: Vec<f32>,
    bit_rev: Vec<usize>,
    cos_table: Vec<f32>,
    sin_table: Vec<f32>,
    real: Vec<f32>,
    imag: Vec<f32>,
    mags: Vec<f32>,
    mag_scale: f32,
}

impl RealFft {
    pub fn new(fft_size: usize) -> Self {
        assert!(
            fft_size >= 2 && fft_size.is_power_of_two(),
            "fftSize must be a power of 2 >= 2, got {fft_size}"
        );
        let half_size = fft_size / 2;
        let mag_scale = (1.0f64 / half_size as f64) as f32;
        let window: Vec<f32> = (0..fft_size)
            .map(|i| {
                (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / fft_size as f64).cos()) as f32
            })
            .collect();
        let bits = (fft_size as f64).log2().round() as u32;
        let mut bit_rev = vec![0usize; fft_size];
        for (i, slot) in bit_rev.iter_mut().enumerate() {
            let mut rev = 0usize;
            for b in 0..bits {
                rev = (rev << 1) | ((i >> b) & 1);
            }
            *slot = rev;
        }
        let mut cos_table = vec![0.0f32; fft_size];
        let mut sin_table = vec![0.0f32; fft_size];
        for i in 0..fft_size {
            let angle = -2.0 * std::f64::consts::PI * i as f64 / fft_size as f64;
            cos_table[i] = angle.cos() as f32;
            sin_table[i] = angle.sin() as f32;
        }
        Self {
            fft_size,
            half_size,
            window,
            bit_rev,
            cos_table,
            sin_table,
            real: vec![0.0; fft_size],
            imag: vec![0.0; fft_size],
            mags: vec![0.0; half_size],
            mag_scale,
        }
    }

    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    pub fn half_size(&self) -> usize {
        self.half_size
    }

    /// Computes Hann-windowed magnitudes for exactly one `fft_size` frame.
    pub fn compute_magnitudes(&mut self, samples: &[f32]) -> Vec<f32> {
        if samples.len() < self.fft_size {
            return Vec::new();
        }
        let n = self.fft_size;
        for i in 0..n {
            let j = self.bit_rev[i];
            self.real[j] = samples[i] * self.window[i];
            self.imag[j] = 0.0;
        }

        let mut m = 2usize;
        while m <= n {
            let m2 = m >> 1;
            let step = n / m;
            for j in 0..m2 {
                let k = j * step;
                let wr = self.cos_table[k];
                let wi = self.sin_table[k];
                let mut i = j;
                while i < n {
                    let idx2 = i + m2;
                    let tr = (wr * self.real[idx2]) - (wi * self.imag[idx2]);
                    let ti = (wr * self.imag[idx2]) + (wi * self.real[idx2]);
                    self.real[idx2] = self.real[i] - tr;
                    self.imag[idx2] = self.imag[i] - ti;
                    self.real[i] = self.real[i] + tr;
                    self.imag[i] = self.imag[i] + ti;
                    i += m;
                }
            }
            m <<= 1;
        }

        let half = self.half_size;
        let scale = self.mag_scale;
        let dc_hypot = (self.real[0] as f64).hypot(self.real[half] as f64) as f32;
        let dc_nyquist = 2.0f32 * dc_hypot;
        self.mags[0] = dc_nyquist * scale;
        for k in 1..half {
            let mag = 2.0f32
                * ((self.real[k] as f64).hypot(self.imag[k] as f64) as f32);
            self.mags[k] = mag * scale;
        }
        self.mags.clone()
    }

    /// Accumulates a magnitude spectrum into a layout, multiplied by
    /// `K = 2 * sqrt(8 / 3)`. Mirrors the reference edge-assignment behaviour.
    pub fn bands(mags: &[f32], bin_width: f64, layout: &BandLayout, clean_assignment: bool) -> Vec<f64> {
        let count = layout.count();
        if count == 0 || mags.is_empty() {
            return Vec::new();
        }
        let k_factor = 2.0 * (8.0f64 / 3.0).sqrt();
        let mut row = vec![0.0f64; count];
        let mut band = 0usize;
        for (k, &mag) in mags.iter().enumerate() {
            let f = k as f64 * bin_width;
            let m = mag as f64;
            if clean_assignment {
                if f < layout.edges[0] || f >= layout.edges[count] {
                    continue;
                }
                while band + 1 < count && f >= layout.edges[band + 1] {
                    band += 1;
                }
                row[band] += m;
                continue;
            }
            let lo = layout.edges[band];
            let hi = layout.edges[band + 1];
            if f < lo || f > hi {
                if band + 1 < count && f >= hi {
                    while band + 1 < count && f >= layout.edges[band + 1] {
                        band += 1;
                    }
                }
                row[band] += m / (hi - lo);
            } else {
                row[band] += m;
            }
        }
        for value in &mut row {
            *value *= k_factor;
        }
        row
    }
}
