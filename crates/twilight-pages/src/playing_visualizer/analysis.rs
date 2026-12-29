//! Display transfer for the native playing-page spectrum. The audio host supplies
//! the measured bars and signed samples; the UI only smooths and presents them.
pub(super) const N: usize = 140;
const BASS: usize = 72;
#[derive(Clone)]
pub(super) struct Analyzer {
    prev: [f32; N],
    next: [f32; N],
    prior_bass: [f32; BASS],
    heights: [f32; N],
    rate: u32,
    phase: f32,
    received: f64,
    painted: Option<f64>,
    active: bool,
    smoothed: bool,
    pub waveform: Vec<f32>,
    peak: Option<f32>,
    rms: Option<f32>,
    lufs: Option<f32>,
}
impl Default for Analyzer {
    fn default() -> Self {
        Self {
            prev: [0.; N],
            next: [0.; N],
            prior_bass: [0.; BASS],
            heights: [0.; N],
            rate: 44100,
            phase: 0.,
            received: 0.,
            painted: None,
            active: false,
            smoothed: false,
            waveform: vec![],
            peak: None,
            rms: None,
            lufs: None,
        }
    }
}
fn unit(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0., 1.) } else { 0. }
}
fn contrast(v: f32) -> f32 {
    let n = unit(v / 1.42);
    let floor = 0.16;
    let c = if n <= floor {
        n * 0.58
    } else {
        floor * 0.58 + ((n - floor) / (1. - floor)).powf(0.68) * (1. - floor * 0.58)
    };
    unit(c * 1.32).powf(0.78)
}
pub(super) fn frequency_tick(f: f32, rate: u32) -> Option<f32> {
    let max = (rate as f32 / 2.).clamp(20., 20000.);
    if f < 20. || f > max {
        return None;
    }
    if max == 20. {
        return Some(0.);
    }
    Some((f / 20.).ln() / (max / 20.).ln())
}
impl Analyzer {
    fn source(&self, i: usize, now: f64) -> f32 {
        let u = unit(((now - self.received) / 0.064) as f32);
        self.prev[i] + (self.next[i] - self.prev[i]) * u * u * (3. - 2. * u)
    }
    pub fn clear(&mut self) {
        *self = Self::default()
    }
    pub fn freeze(&mut self) {
        let readings = (self.peak, self.rms, self.lufs, self.rate);
        self.clear();
        (self.peak, self.rms, self.lufs, self.rate) = readings;
        self.waveform.resize(256, 0.);
    }
    pub fn active(&self) -> bool {
        self.active
    }
    pub(super) fn stabilized_bars(&self) -> &[f32] {
        &self.next
    }
    pub(super) fn clear_smoothing(&mut self) {
        // Reset the intake filter, not the audio tap. A subsequent pause must
        // still clear the displayed spectrum even if the control held sampling.
        self.smoothed = false;
        self.prev.fill(0.);
        self.next.fill(0.);
    }
    pub fn raw_levels(&self) -> (Option<f32>, Option<f32>, Option<f32>) {
        if self.active { (self.peak, self.rms, self.lufs) } else { (None, None, None) }
    }
    pub fn crest_db(&self) -> Option<f32> {
        // The native tap measures both values in the same block, floored at -120 dBFS.
        let (peak, rms) = (self.peak?, self.rms?);
        (rms > -120. && peak >= rms).then_some(peak - rms)
    }
    pub fn crest_fill(&self) -> f32 {
        self.crest_db().map_or(0., |db| unit(db / 15.))
    }
    pub fn level(&self) -> Option<f32> {
        self.lufs.or(self.rms)
    }
    pub fn using_rms(&self) -> bool {
        self.lufs.is_none() && self.rms.is_some()
    }
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
    /// A partial/synthetic analysis frame never substitutes invented spectral bars.
    pub fn ingest(
        &mut self,
        now: f64,
        rate: u32,
        bars: &[f64],
        wave: &[f64],
        peak: f64,
        rms: f64,
        lufs: Option<f64>,
    ) {
        if bars.len() != N || rate == 0 {
            self.clear();
            return;
        }
        let mut bridged = [0.; N];
        let raw = |i: usize| unit(bars[i.min(N - 1)] as f32);
        for (i, v) in bridged.iter_mut().enumerate() {
            let curr = raw(i);
            if i < 16 {
                *v = curr;
                continue;
            }
            let (l, r) = (raw(i - 1), raw(i + 1));
            let bridge = (l.min(r) * 0.9)
                .max((l + r) * 0.44)
                .max(raw(i - 2).min(raw(i + 2)) * 0.76);
            *v = curr + (bridge - curr).max(0.) * 0.72 * unit((i - 16) as f32 / 24.);
        }
        for i in 0..N {
            let value = if i < 20 {
                bridged[i]
            } else {
                bridged[i - 1] * 0.2 + bridged[i] * 0.6 + bridged[(i + 1).min(N - 1)] * 0.2
            };
            self.prev[i] = self.source(i, now);
            let prior = self.next[i];
            self.next[i] = if self.smoothed {
                prior + (value - prior) * if value >= prior { 0.52 } else { 0.24 }
            } else {
                value
            };
        }
        self.rate = rate;
        self.received = now;
        self.active = true;
        self.smoothed = true;
        let finite = |d: f64| (d as f32).is_finite().then_some(d as f32);
        self.peak = finite(peak);
        self.rms = finite(rms);
        self.lufs = lufs.and_then(finite);
        self.waveform.clear();
        let sample = |i: usize| {
            let v = wave[i] as f32;
            if v.is_finite() { v } else { 0. }
        };
        let max = (0..wave.len()).map(|i| sample(i).abs()).fold(0., f32::max);
        let gain = if max > 0. {
            (0.72 / max).clamp(1., 3.2)
        } else {
            1.
        };
        self.waveform.extend((0..wave.len()).map(|i| {
            let v = sample(i.saturating_sub(1)) * 0.12
                + sample(i) * 0.76
                + sample((i + 1).min(wave.len() - 1)) * 0.12;
            (v * gain).clamp(-1., 1.)
        }));
    }
    pub fn paint(&mut self, now: f64) -> &[f32; N] {
        if !self.active {
            return &self.heights;
        }
        let dt = self
            .painted
            .replace(now)
            .map_or(1. / 60., |t| (now - t) as f32)
            .clamp(0.001, 0.05);
        let raw: [f32; N] = std::array::from_fn(|i| self.source(i, now));
        let (mut mass, mut weighted, mut flux) = (0., 0., 0.);
        for (i, &v) in raw[..BASS].iter().enumerate() {
            mass += v;
            weighted += v * i as f32 / (BASS - 1) as f32;
            flux += (v - self.prior_bass[i]).abs();
            self.prior_bass[i] = v
        }
        if mass > 0.001 {
            self.phase += dt
                * (0.65 + 1.25 * weighted / mass + 1.8 * unit(flux / (BASS as f32 * 0.08)))
                * 0.35
        }
        let max = (self.rate as f32 / 2.).clamp(20., 20000.);
        for (i, &v) in raw.iter().enumerate() {
            let mut level = v;
            if i < BASS && v >= 0.14 {
                let local = &raw[i.saturating_sub(5)..=(i + 5).min(BASS - 1)];
                let range = local.iter().copied().fold(0., f32::max)
                    - local.iter().copied().fold(1., f32::min);
                let depth = 0.24 + 0.28 * (1. - unit(range / 0.2));
                let bin =
                    20. * (max / 20.).powf(i as f32 / (N - 1) as f32) * 8192. / self.rate as f32;
                let p = self.phase;
                let n = i as f32 + 1.;
                let contour = 0.56 * (bin * 5. + p * 1.7).sin()
                    + 0.28 * (n * 1.618 + bin * 0.73 - p * 2.3).sin()
                    + 0.16 * (n * 2.37 + p * 0.9).sin();
                level = unit(level * (1. + depth * contour * 0.5))
            }
            let target = contrast(level);
            let h = &mut self.heights[i];
            let tau = if target > *h { 0.014 } else { 0.16 };
            *h += (target - *h) * (1. - (-dt / tau).exp());
        }
        &self.heights
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn meter_uses_source_clock_and_signed_waveform() {
        let mut m = Analyzer::default();
        let mut b = [0.; N];
        b[75] = 0.8;
        m.ingest(1., 96000, &b, &[-1., 0., 1.], -10., -24., Some(-19.7));
        assert_eq!(m.sample_rate(), 96000);
        assert!(m.active());
        assert!(m.waveform[0] < 0. && m.waveform[2] > 0.);
        assert_eq!(m.paint(1.)[75], 0.);
        let h = m.paint(1.064);
        assert!(h[75] > h[74] && h[74] > 0. && h[0] == 0.);
        assert_eq!(m.level(), Some(-19.7));
        assert!(!m.using_rms());
        assert_eq!(m.crest_db(), Some(14.));
        m.clear();
        assert!(!m.active());
        assert_eq!(m.paint(2.)[75], 0.);
        assert_eq!(m.crest_db(), None)
    }
    #[test]
    fn pause_after_a_control_clears_the_last_presented_bars() {
        let mut a = Analyzer::default();
        a.ingest(0., 48000, &[0.7; N], &[0.3, -0.2], -16., -20., None);
        assert!(a.paint(0.1).iter().any(|v| *v > 0.));
        a.clear_smoothing();
        assert!(a.active());
        a.freeze();
        assert!(a.paint(0.2).iter().all(|v| *v == 0.));
        assert!(!a.active());
        assert!(a.waveform.iter().all(|v| *v == 0.));
        assert_eq!(a.level(), Some(-20.));
        assert!(a.using_rms());
        assert_eq!(a.crest_db(), Some(4.));
        assert_eq!(a.raw_levels(), (None, None, None));
    }
    #[test]
    fn crest_uses_the_tap_even_when_the_spectrum_changes() {
        let mut a = Analyzer::default();
        for (i, bars) in [[0.; N], [1.; N]].iter().enumerate() {
            a.ingest(i as f64, 48000, bars, &[], -3., -12., Some(-14.));
            a.paint(i as f64 + 0.1);
            assert_eq!(a.crest_db(), Some(9.));
            assert_eq!(a.crest_fill(), 0.6);
        }
        a.ingest(2., 48000, &[0.; N], &[], -1., -23., None);
        assert_eq!(a.crest_db(), Some(22.));
        assert_eq!(a.crest_fill(), 1.);
        a.ingest(3., 48000, &[0.; N], &[], -6., -6., None);
        assert_eq!(a.crest_db(), Some(0.));
    }
    #[test]
    fn missing_or_silent_levels_do_not_create_a_crest() {
        let mut a = Analyzer::default();
        for (peak, rms) in [(-120., -120.), (-40., -20.), (f64::NAN, -20.), (-3., f64::NAN)] {
            a.ingest(0., 48000, &[0.5; N], &[], peak, rms, None);
            a.paint(0.1);
            assert_eq!(a.crest_db(), None);
            assert_eq!(a.crest_fill(), 0.);
        }
        assert_eq!(a.level(), None);
    }
    #[test]
    fn ticks_end_at_the_actual_nyquist() {
        assert_eq!(frequency_tick(20000., 44100), Some(1.));
        assert!(frequency_tick(1000., 96000).unwrap() > 0.5);
        assert_eq!(frequency_tick(20000., 32000), None)
    }
}
