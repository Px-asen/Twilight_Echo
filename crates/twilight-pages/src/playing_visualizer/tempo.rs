//! Estimate tempo from the actual visualization tap when a recording has no
//! metadata. The sampling clock is monotonic wall time, not transport time.
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Tempo {
    samples: VecDeque<(f64, f64)>,
    previous: Vec<f32>,
    rms: f64,
    peak: f64,
    last_check: Option<f64>,
    candidates: VecDeque<f64>,
    stable: Option<(f64, f64)>,
}
pub(super) fn normalize(x: f64) -> Option<f64> {
    (x.is_finite() && (30. ..=300.).contains(&x)).then(|| (x * 10.).round() / 10.)
}
fn score(s: &[f64], lag: usize) -> f64 {
    s.iter().skip(lag).zip(s).map(|(a, b)| a * b).sum()
}
fn peak_interval(samples: &VecDeque<(f64, f64)>, strengths: &[f64]) -> Option<(f64, f64)> {
    let max = strengths.iter().copied().fold(0., f64::max);
    if max <= 1e-6 {
        return None;
    }
    let threshold = (max * 0.35).max(strengths.iter().sum::<f64>() / strengths.len() as f64 * 1.8);
    let mut peaks: Vec<(f64, f64)> = vec![];
    for i in 1..strengths.len() - 1 {
        let (t, v) = samples[i];
        if v < threshold || v < strengths[i - 1] || v < strengths[i + 1] {
            continue;
        }
        if let Some(last) = peaks.last_mut()
            && t - last.0 < 165.
        {
            if v > last.1 {
                *last = (t, v)
            }
            continue;
        }
        peaks.push((t, v))
    }
    if peaks.len() < 8 {
        return None;
    }
    let mut diffs = peaks
        .windows(2)
        .map(|w| w[1].0 - w[0].0)
        .filter(|v| (300. ..=1000.).contains(v))
        .collect::<Vec<_>>();
    if diffs.len() < 7 {
        return None;
    }
    diffs.sort_by(f64::total_cmp);
    let k = diffs.len() / 2;
    let median = if diffs.len() % 2 == 0 {
        (diffs[k - 1] + diffs[k]) / 2.
    } else {
        diffs[k]
    };
    diffs.retain(|v| (v - median).abs() <= median * 0.18);
    let n = diffs.len();
    if n < 7 {
        return None;
    }
    let mean = diffs.iter().sum::<f64>() / n as f64;
    let deviation = diffs.iter().map(|v| (v - mean).abs()).sum::<f64>() / n as f64;
    Some((
        60000. / mean,
        (n as f64 / 12.).min(1.) * (1. - deviation / (mean * 0.18)).clamp(0., 1.),
    ))
}
impl Tempo {
    pub fn reset(&mut self) {
        *self = Self::default()
    }
    pub fn push(
        &mut self,
        ms: f64,
        bars: &[f32],
        wave: &[f64],
        rms_db: f64,
        reference: Option<f64>,
    ) -> Option<f64> {
        if !ms.is_finite() || bars.is_empty() {
            self.reset();
            return None;
        }
        if self
            .samples
            .back()
            .is_some_and(|(t, _)| ms - *t > 3000. || ms < *t)
        {
            self.reset()
        }
        let new_rms = if rms_db.is_finite() {
            10_f64.powf(rms_db / 20.)
        } else {
            0.
        };
        let new_peak = wave
            .iter()
            .filter(|v| v.is_finite())
            .map(|v| v.abs())
            .fold(0., f64::max);
        let n = bars.len().min(self.previous.len());
        let onset = if n == 0 {
            0.
        } else {
            bars.iter()
                .zip(&self.previous)
                .map(|(a, b)| f64::from((a - b).max(0.)))
                .sum::<f64>()
                / n as f64
                + (new_rms - self.rms).max(0.) * 0.35
                + (new_peak - self.peak).max(0.) * 0.55
        };
        self.rms = new_rms;
        self.peak = new_peak;
        self.previous.clear();
        self.previous.extend_from_slice(bars);
        self.samples.push_back((ms, onset));
        while self.samples.front().is_some_and(|(t, _)| *t < ms - 20000.) {
            self.samples.pop_front();
        }
        let span = ms - self.samples[0].0;
        if span < 8000. {
            return None;
        }
        let held = self
            .stable
            .filter(|(t, _)| ms - *t <= 15000.)
            .map(|(_, b)| b);
        if self.last_check.is_some_and(|t| ms - t < 500.) {
            return held;
        }
        self.last_check = Some(ms);
        let frame = span / (self.samples.len() - 1) as f64;
        let lo = (300. / frame).round().max(1.) as usize;
        let hi = ((1000. / frame).round() as usize).max(lo);
        let s = self.samples.iter().map(|(_, v)| *v).collect::<Vec<_>>();
        let energy = s.iter().map(|v| v * v).sum::<f64>();
        if energy <= 1e-6 {
            return held;
        }
        let mut best = (0usize, 0.);
        for lag in lo..=hi.min(s.len() - 1) {
            let v = score(&s, lag);
            if v > best.1 {
                best = (lag, v)
            }
        }
        if best.0 == 0 {
            return held;
        }
        let mut b = 60000. / (best.0 as f64 * frame);
        let mut confidence = (best.1 / energy).clamp(0., 1.);
        let mut corrected = false;
        let mut combined = 0.;
        let mut weighted = 0.;
        let lower = best.0 / 2;
        let upper = best.0.div_ceil(2);
        for lag in lower..=upper {
            if lag < lo || lag >= best.0 || 60000. / (lag as f64 * frame) > 200. {
                continue;
            }
            let v = score(&s, lag);
            combined += v;
            weighted += lag as f64 * v
        }
        if combined > 0. && weighted > 0. {
            let faster = 60000. * combined / (weighted * frame);
            if (best.0 > ((lo as f64 + 1000. / frame) / 2.).round() as usize
                || ((85. ..=115.).contains(&b) && faster >= 170.))
                && combined >= best.1 * if faster >= 150. { 0.30 } else { 0.45 }
            {
                b = faster;
                confidence = (combined * 2. / energy).clamp(0., 1.);
                corrected = true
            }
        }
        b = normalize(b)?;
        if let Some((p, c)) = peak_interval(&self.samples, &s)
            && c >= 0.58
            && ((p - b).abs() <= (b * 0.08).max(6.) || (!corrected && c >= confidence * 0.85))
        {
            b = normalize(p)?;
            confidence = confidence.max(c)
        }
        if let Some(r) = reference.and_then(normalize) {
            let tol = (r * 0.08).max(5.);
            if (b - r).abs() <= tol {
                if r >= 150. {
                    b = r
                }
                confidence = confidence.max(0.62)
            } else if [0.25, 0.5, 2., 4.]
                .into_iter()
                .map(|k| b * k)
                .any(|n| (60. ..=200.).contains(&n) && (r - n).abs() <= tol)
            {
                b = r;
                confidence = confidence.max(0.62)
            }
        }
        self.candidates.push_back(b);
        if self.candidates.len() > 3 {
            self.candidates.pop_front();
        }
        if confidence < 0.62
            || self.candidates.len() < 3
            || self.candidates.iter().copied().fold(0., f64::max)
                - self
                    .candidates
                    .iter()
                    .copied()
                    .fold(f64::INFINITY, f64::min)
                > 3.
        {
            return held;
        }
        self.stable = Some((ms, b));
        Some(b)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn pulse(bpm: f64, wave_only: bool) -> f64 {
        let mut m = Tempo::default();
        let mut last = None;
        for i in 0..=400 {
            let t = f64::from(i * 50);
            let period = 60000. / bpm;
            let phase = t % period;
            let beat = phase < 50. || period - phase < 50.;
            let v = if beat { 1. } else { 0.08 };
            let b = if wave_only { 0. } else { v };
            last = m.push(
                t,
                &[b as f32; 16],
                &[v, -v * 0.8],
                if beat && !wave_only { -8. } else { -24. },
                None,
            );
            if t < 8000. {
                assert!(last.is_none())
            }
        }
        last.unwrap()
    }
    #[test]
    fn tempo_uses_real_onsets_not_frame_count() {
        assert!((pulse(120., false) - 120.).abs() < 3.);
        assert!((pulse(90., false) - 90.).abs() < 3.);
        assert!((pulse(120., true) - 120.).abs() < 3.)
    }
    #[test]
    fn silence_or_a_new_source_is_not_an_estimate() {
        let mut m = Tempo::default();
        for i in 0..500 {
            assert_eq!(
                m.push(f64::from(i * 50), &[0.; 140], &[0.], -120., None),
                None
            )
        }
        m.reset();
        assert!(m.samples.is_empty());
    }
}
