//! Equalizer presets, biquad coefficients and frequency-response sampling.

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

pub const EQ_MIN_FREQ_HZ: f64 = 20.0;
pub const EQ_MAX_FREQ_HZ: f64 = 20_000.0;
pub const EQ_GAIN_MIN_DB: f64 = -18.0;
pub const EQ_GAIN_MAX_DB: f64 = 18.0;
pub const EQ_MAX_BANDS: usize = 32;
pub const EQ_DEFAULT_SAMPLE_RATE: f64 = 48_000.0;
pub const EQ_DEFAULT_POINT_COUNT: usize = 256;

const GAIN_EPSILON_DB: f64 = 0.0001;
const MAGNITUDE_FLOOR: f64 = 1e-12;

/// Default 10-band ISO center frequencies (`DEFAULT_BAND_FREQUENCIES` in `equalizerPageLogic.ts`).
pub const DEFAULT_EQ_10_FREQUENCIES: &[f64] = &[
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

/// Full 32-band ISO 1/3-octave graphic EQ frequencies spanning 20 Hz to 20 kHz.
pub const DEFAULT_EQ_32_FREQUENCIES: &[f64] = &[
    20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0,
    500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0,
    8000.0, 10000.0, 12500.0, 14000.0, 16000.0, 20000.0,
];

/// Equalizer operating mode (`graphic` forces Peak filters, `parametric` allows all 8 filter types).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqMode {
    #[default]
    Graphic,
    Parametric,
}

/// All 8 RBJ biquad filter types supported by `ParametricEqProcessor` / `eqResponse.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqFilterType {
    #[default]
    Peak,
    LowShelf,
    HighShelf,
    BandPass,
    LowPass,
    HighPass,
    AllPass,
    Notch,
}

impl EqFilterType {
    pub const ALL: &'static [Self] = &[
        Self::Peak,
        Self::LowShelf,
        Self::HighShelf,
        Self::BandPass,
        Self::LowPass,
        Self::HighPass,
        Self::AllPass,
        Self::Notch,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Peak => "peak",
            Self::LowShelf => "lowShelf",
            Self::HighShelf => "highShelf",
            Self::BandPass => "bandPass",
            Self::LowPass => "lowPass",
            Self::HighPass => "highPass",
            Self::AllPass => "allPass",
            Self::Notch => "notch",
        }
    }

    pub const fn label(self) -> &'static str {
        self.localized_label(crate::UiLocale::ZhCn)
    }

    pub const fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::Peak => crate::l(locale, "峰值", "Peak"),
            Self::LowShelf => crate::l(locale, "低频搁架", "Low Shelf"),
            Self::HighShelf => crate::l(locale, "高频搁架", "High Shelf"),
            Self::BandPass => crate::l(locale, "带通", "Band Pass"),
            Self::LowPass => crate::l(locale, "低通", "Low Pass"),
            Self::HighPass => crate::l(locale, "高通", "High Pass"),
            Self::AllPass => crate::l(locale, "全通", "All Pass"),
            Self::Notch => crate::l(locale, "陷波", "Notch"),
        }
    }

    pub const fn uses_gain(self) -> bool {
        matches!(self, Self::Peak | Self::LowShelf | Self::HighShelf)
    }

    pub fn from_str_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|f| f.as_str() == id)
    }
}

/// Single equalizer band (`EqualizerBand` in `src/shared/audioEngineTypes.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqBandModel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_mask: Option<u32>,
    pub frequency: f64,
    pub gain: f64,
    pub q: f64,
    pub filter_type: EqFilterType,
    pub enabled: bool,
}

impl EqBandModel {
    pub fn peak(frequency: f64, gain: f64, q: f64) -> Self {
        Self {
            channel_mask: Some(u32::MAX),
            frequency: frequency.clamp(10.0, EQ_MAX_FREQ_HZ),
            gain: gain.clamp(-24.0, 24.0),
            q: q.clamp(0.1, 20.0),
            filter_type: EqFilterType::Peak,
            enabled: true,
        }
    }
}

/// Returns default 10-band EQ (`DEFAULT_EQ_10_FREQUENCIES`, flat 0 dB, Q = 1.0).
pub fn default_eq_bands_10() -> Vec<EqBandModel> {
    DEFAULT_EQ_10_FREQUENCIES
        .iter()
        .map(|&f| EqBandModel::peak(f, 0.0, 1.0))
        .collect()
}

/// Returns default 32-band 1/3-octave ISO graphic EQ (`EQ_MAX_BANDS = 32`, flat 0 dB, Q = 4.32).
pub fn default_eq_bands_32() -> Vec<EqBandModel> {
    DEFAULT_EQ_32_FREQUENCIES
        .iter()
        .map(|&f| EqBandModel::peak(f, 0.0, 4.32))
        .collect()
}

/// Built-in equalizer preset definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqPresetModel {
    pub id: String,
    pub name: String,
    pub mode: EqMode,
    pub preamp_db: f64,
    pub bands: Vec<EqBandModel>,
}

/// Factory presets matching `builtInEqPresets` in `equalizerPageLogic.ts`.
pub fn builtin_eq_presets() -> Vec<EqPresetModel> {
    let apply_gains = |gains: &[f64], mode: EqMode| -> Vec<EqBandModel> {
        DEFAULT_EQ_10_FREQUENCIES
            .iter()
            .zip(gains.iter())
            .enumerate()
            .map(|(i, (&f, &g))| {
                let q = if mode == EqMode::Parametric && (4..=6).contains(&i) {
                    1.3
                } else {
                    1.0
                };
                EqBandModel::peak(f, g, q)
            })
            .collect()
    };

    vec![
        EqPresetModel {
            id: "flat".into(),
            name: "Flat".into(),
            mode: EqMode::Graphic,
            preamp_db: 0.0,
            bands: default_eq_bands_10(),
        },
        EqPresetModel {
            id: "warm".into(),
            name: "Warm".into(),
            mode: EqMode::Graphic,
            preamp_db: -1.0,
            bands: apply_gains(
                &[2.4, 1.8, 1.1, 0.4, 0.0, -0.4, -0.5, 0.2, 0.8, 1.0],
                EqMode::Graphic,
            ),
        },
        EqPresetModel {
            id: "vocal".into(),
            name: "Vocal".into(),
            mode: EqMode::Parametric,
            preamp_db: -1.5,
            bands: apply_gains(
                &[-1.0, -0.8, -0.2, 0.7, 1.6, 2.4, 2.0, 1.1, 0.2, -0.6],
                EqMode::Parametric,
            ),
        },
        EqPresetModel {
            id: "night".into(),
            name: "Night".into(),
            mode: EqMode::Graphic,
            preamp_db: -2.0,
            bands: apply_gains(
                &[-2.5, -2.0, -1.1, -0.4, 0.0, 0.3, 0.2, -0.2, -0.8, -1.4],
                EqMode::Graphic,
            ),
        },
    ]
}

/// Normalized RBJ biquad filter coefficients (`b0, b1, b2, a1, a2`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiquadCoefficients {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Default for BiquadCoefficients {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }
}

/// Sampled frequency response coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqResponsePoint {
    pub frequency: f64,
    pub db: f64,
}

/// Source column selected when parsing an AutoEq headphone frequency-response CSV.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoEqSourceColumn {
    #[default]
    Smoothed,
    Raw,
}

impl AutoEqSourceColumn {
    #[must_use]
    pub const fn label(self) -> &'static str {
        self.localized_label(crate::UiLocale::ZhCn)
    }

    #[must_use]
    pub const fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::Smoothed => crate::l(locale, "平滑", "Smoothed"),
            Self::Raw => crate::l(locale, "原始", "Raw"),
        }
    }
}

/// Imported AutoEq headphone measurement + target curves projected to the EQ view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedFrequencyResponseView {
    pub source_name: String,
    pub source_column: AutoEqSourceColumn,
    pub source_curve: Vec<EqResponsePoint>,
    pub target_curve: Vec<EqResponsePoint>,
}

/// Sampled acoustic comparison curves (`M(f)`, `T(f)`, `H(f)` without preamp, `R(f) = M(f) + H(f)`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrequencyResponseComparison {
    pub source: Vec<EqResponsePoint>,
    pub target: Vec<EqResponsePoint>,
    pub combined_filter: Vec<EqResponsePoint>,
    pub corrected: Vec<EqResponsePoint>,
}

fn clamp_biquad_frequency(frequency: f64, sample_rate: f64) -> f64 {
    let nyquist = (sample_rate * 0.5).max(1.0);
    frequency.clamp(10.0, nyquist * 0.98)
}

fn clamp_biquad_q(q: f64) -> f64 {
    q.clamp(0.1, 20.0)
}

fn normalize_biquad(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> BiquadCoefficients {
    if a0.abs() < 1e-12 {
        return BiquadCoefficients::default();
    }
    BiquadCoefficients {
        b0: b0 / a0,
        b1: b1 / a0,
        b2: b2 / a0,
        a1: a1 / a0,
        a2: a2 / a0,
    }
}

/// Exact RBJ biquad formula matching `computeBiquadCoefficients` in `src/shared/eqResponse.ts`.
pub fn compute_biquad_coefficients(
    filter_type: EqFilterType,
    frequency: f64,
    gain_db: f64,
    q: f64,
    sample_rate: f64,
) -> BiquadCoefficients {
    let f = clamp_biquad_frequency(frequency, sample_rate);
    let q_clamped = clamp_biquad_q(q);
    let w0 = (2.0 * PI * f) / sample_rate.max(1.0);
    let sin_w0 = w0.sin();
    let cos_w0 = w0.cos();
    let alpha = sin_w0 / (2.0 * q_clamped);
    let a = 10.0_f64.powf(gain_db / 40.0);

    match filter_type {
        EqFilterType::Peak => normalize_biquad(
            1.0 + alpha * a,
            -2.0 * cos_w0,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos_w0,
            1.0 - alpha / a,
        ),
        EqFilterType::LowShelf => {
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
            normalize_biquad(
                a * (a + 1.0 - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                2.0 * a * (a - 1.0 - (a + 1.0) * cos_w0),
                a * (a + 1.0 - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                a + 1.0 + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                -2.0 * (a - 1.0 + (a + 1.0) * cos_w0),
                a + 1.0 + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
            )
        }
        EqFilterType::HighShelf => {
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
            normalize_biquad(
                a * (a + 1.0 + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                -2.0 * a * (a - 1.0 + (a + 1.0) * cos_w0),
                a * (a + 1.0 + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                a + 1.0 - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                2.0 * (a - 1.0 - (a + 1.0) * cos_w0),
                a + 1.0 - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
            )
        }
        EqFilterType::LowPass => normalize_biquad(
            (1.0 - cos_w0) * 0.5,
            1.0 - cos_w0,
            (1.0 - cos_w0) * 0.5,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        ),
        EqFilterType::HighPass => normalize_biquad(
            (1.0 + cos_w0) * 0.5,
            -(1.0 + cos_w0),
            (1.0 + cos_w0) * 0.5,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        ),
        EqFilterType::BandPass => {
            normalize_biquad(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
        }
        EqFilterType::AllPass => normalize_biquad(
            1.0 - alpha,
            -2.0 * cos_w0,
            1.0 + alpha,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        ),
        EqFilterType::Notch => normalize_biquad(
            1.0,
            -2.0 * cos_w0,
            1.0,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        ),
    }
}

/// Evaluates `|H(e^jw)|` in dB for normalized biquad coefficients at `frequency` Hz.
pub fn magnitude_db_at_frequency(
    coeffs: BiquadCoefficients,
    frequency: f64,
    sample_rate: f64,
) -> f64 {
    let w = (2.0 * PI * frequency) / sample_rate.max(1.0);
    let cos1 = w.cos();
    let sin1 = w.sin();
    let cos2 = (2.0 * w).cos();
    let sin2 = (2.0 * w).sin();

    let num_real = coeffs.b0 + coeffs.b1 * cos1 + coeffs.b2 * cos2;
    let num_imag = -(coeffs.b1 * sin1 + coeffs.b2 * sin2);
    let den_real = 1.0 + coeffs.a1 * cos1 + coeffs.a2 * cos2;
    let den_imag = -(coeffs.a1 * sin1 + coeffs.a2 * sin2);

    let num_mag = num_real.hypot(num_imag);
    let den_mag = den_real.hypot(den_imag).max(MAGNITUDE_FLOOR);
    let mag = (num_mag / den_mag).max(MAGNITUDE_FLOOR);
    20.0 * mag.log10()
}

pub const fn effective_eq_filter_type(band: &EqBandModel, mode: EqMode) -> EqFilterType {
    match mode {
        EqMode::Graphic => EqFilterType::Peak,
        EqMode::Parametric => band.filter_type,
    }
}

pub fn is_eq_band_active(band: &EqBandModel, mode: EqMode) -> bool {
    if !band.enabled {
        return false;
    }
    let kind = effective_eq_filter_type(band, mode);
    if !kind.uses_gain() {
        return true;
    }
    band.gain.abs() > GAIN_EPSILON_DB
}

pub fn sample_log_frequencies(count: usize, min_freq: f64, max_freq: f64) -> Vec<f64> {
    let n = count.max(2);
    let log_min = min_freq.max(1.0).log10();
    let log_max = max_freq.max(min_freq + 1.0).log10();
    (0..n)
        .map(|i| {
            let ratio = i as f64 / (n - 1) as f64;
            10.0_f64.powf(log_min + ratio * (log_max - log_min))
        })
        .collect()
}

/// Computes single-band log-spaced frequency response curve.
pub fn compute_band_response(
    band: &EqBandModel,
    mode: EqMode,
    sample_rate: f64,
    point_count: usize,
) -> Vec<EqResponsePoint> {
    let freqs = sample_log_frequencies(point_count, EQ_MIN_FREQ_HZ, EQ_MAX_FREQ_HZ);
    if !is_eq_band_active(band, mode) {
        return freqs
            .into_iter()
            .map(|frequency| EqResponsePoint { frequency, db: 0.0 })
            .collect();
    }
    let coeffs = compute_biquad_coefficients(
        effective_eq_filter_type(band, mode),
        band.frequency,
        band.gain,
        band.q,
        sample_rate,
    );
    freqs
        .into_iter()
        .map(|frequency| EqResponsePoint {
            frequency,
            db: magnitude_db_at_frequency(coeffs, frequency, sample_rate),
        })
        .collect()
}

/// Computes composite EQ response across `bands` + `preamp_db`.
pub fn compute_composite_response(
    bands: &[EqBandModel],
    preamp_db: f64,
    mode: EqMode,
    sample_rate: f64,
    point_count: usize,
) -> Vec<EqResponsePoint> {
    let freqs = sample_log_frequencies(point_count, EQ_MIN_FREQ_HZ, EQ_MAX_FREQ_HZ);
    let mut totals = vec![preamp_db; freqs.len()];
    for band in bands {
        if !is_eq_band_active(band, mode) {
            continue;
        }
        let coeffs = compute_biquad_coefficients(
            effective_eq_filter_type(band, mode),
            band.frequency,
            band.gain,
            band.q,
            sample_rate,
        );
        for (idx, &f) in freqs.iter().enumerate() {
            totals[idx] += magnitude_db_at_frequency(coeffs, f, sample_rate);
        }
    }
    freqs
        .into_iter()
        .zip(totals)
        .map(|(frequency, db)| EqResponsePoint { frequency, db })
        .collect()
}

/// Samples a monotonically ascending frequency-response curve at `frequency` Hz using
/// log10-frequency linear interpolation. Returns `None` outside `[first, last]`.
#[must_use]
pub fn sample_frequency_curve_at(curve: &[EqResponsePoint], frequency: f64) -> Option<f64> {
    if curve.is_empty() || !frequency.is_finite() || frequency <= 0.0 {
        return None;
    }
    if frequency < curve[0].frequency || frequency > curve[curve.len() - 1].frequency {
        return None;
    }

    let mut low = 0usize;
    let mut high = curve.len() - 1;
    while low <= high {
        let mid = (low + high) / 2;
        let pt = curve[mid];
        if pt.frequency == frequency {
            return Some(pt.db);
        }
        if pt.frequency < frequency {
            low = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            high = mid - 1;
        }
    }

    if low == 0 || low >= curve.len() {
        return None;
    }
    let left = curve[low - 1];
    let right = curve[low];
    if left.frequency <= 0.0 || right.frequency <= left.frequency {
        return None;
    }
    let ratio = (frequency.log10() - left.frequency.log10())
        / (right.frequency.log10() - left.frequency.log10());
    Some(left.db + ratio * (right.db - left.db))
}

/// Computes acoustic comparison curves over `frequencies` where source, target, and filter are all in range.
/// Caller should pass `filter_response` computed with `preamp_db = 0.0` (digital preamp excluded).
#[must_use]
pub fn compute_frequency_response_comparison(
    imported: &ImportedFrequencyResponseView,
    filter_response: &[EqResponsePoint],
    frequencies: &[f64],
) -> FrequencyResponseComparison {
    let mut out = FrequencyResponseComparison::default();
    for &frequency in frequencies {
        let Some(source_db) = sample_frequency_curve_at(&imported.source_curve, frequency) else {
            continue;
        };
        let Some(target_db) = sample_frequency_curve_at(&imported.target_curve, frequency) else {
            continue;
        };
        let Some(filter_db) = sample_frequency_curve_at(filter_response, frequency) else {
            continue;
        };
        out.source.push(EqResponsePoint {
            frequency,
            db: source_db,
        });
        out.target.push(EqResponsePoint {
            frequency,
            db: target_db,
        });
        out.combined_filter.push(EqResponsePoint {
            frequency,
            db: filter_db,
        });
        out.corrected.push(EqResponsePoint {
            frequency,
            db: source_db + filter_db,
        });
    }
    out
}

/// Maps `freq_hz` (`20..=20000`) to logarithmic `[0.0, 1.0]` X ratio.
pub fn freq_to_log_ratio(freq_hz: f64) -> f64 {
    let min_l = EQ_MIN_FREQ_HZ.log10();
    let max_l = EQ_MAX_FREQ_HZ.log10();
    ((freq_hz.clamp(EQ_MIN_FREQ_HZ, EQ_MAX_FREQ_HZ).log10() - min_l) / (max_l - min_l))
        .clamp(0.0, 1.0)
}

/// Maps logarithmic `[0.0, 1.0]` X ratio back to `freq_hz`.
pub fn log_ratio_to_freq(ratio: f64) -> f64 {
    let min_l = EQ_MIN_FREQ_HZ.log10();
    let max_l = EQ_MAX_FREQ_HZ.log10();
    10.0_f64.powf(min_l + ratio.clamp(0.0, 1.0) * (max_l - min_l))
}

/// Maps gain (`-18..=+18 dB`) to normalized `[0.0, 1.0]` bottom-to-top ratio (1.0 = +18dB, 0.0 = -18dB).
pub fn gain_to_unit_ratio(gain_db: f64, min_db: f64, max_db: f64) -> f64 {
    if (max_db - min_db).abs() < 1e-6 {
        return 0.5;
    }
    ((gain_db - min_db) / (max_db - min_db)).clamp(0.0, 1.0)
}

/// Inverse of [`gain_to_unit_ratio`].
pub fn unit_ratio_to_gain(ratio: f64, min_db: f64, max_db: f64) -> f64 {
    min_db + ratio.clamp(0.0, 1.0) * (max_db - min_db)
}
