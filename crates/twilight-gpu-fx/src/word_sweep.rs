//! A phrase moves one edge through the cumulative shaped advances. Compute the
//! travel knots once, then keep only the part of that journey visible in each
//! syllable. Padding and line height are per-word, not first-word constants.
use super::{
    KaraokeMaskKeyframe as Frame, KaraokeMaskPlan as Plan, KaraokeWordTiming as Word,
    LyricDirection as Dir,
};
#[derive(Clone, Copy)]
struct Knot {
    phase: f64,
    travel: f64,
    fade: f64,
}
struct Line<'a> {
    words: &'a [Word],
    before: Vec<f64>,
    knots: Vec<Knot>,
    duration: f64,
}
impl<'a> Line<'a> {
    fn new(words: &'a [Word], start: f64, end: f64) -> Self {
        let duration = (words
            .iter()
            .map(|w| w.end_time_sec)
            .fold(end.max(0.), f64::max)
            - start)
            * 1000.;
        let mut before = Vec::with_capacity(words.len());
        let mut knots = Vec::with_capacity(words.len() * 2 + 1);
        let mut k = Knot {
            phase: 0.,
            travel: 0.,
            fade: 0.,
        };
        knots.push(k);
        let (mut last, mut prefix) = (0., 0.);
        for (i, w) in words.iter().enumerate() {
            before.push(prefix);
            prefix += w.width_px;
            let from = (w.time_sec - start) * 1000.;
            if from > last {
                k.phase += (from - last) / duration;
                knots.push(k);
                last = from
            }
            // Untimed punctuation still occupies shaped space. Jump across it
            // at this timestamp, or all later syllables lag by its advance.
            let dur = (w.end_time_sec - w.time_sec).max(0.) * 1000.;
            if dur > 0. {
                k.phase += dur / duration;
                last += dur;
            }
            k.travel += w.width_px;
            if i == 0 {
                k.fade += 1.5;
            }
            if i + 1 == words.len() {
                k.fade += 0.5;
            }
            knots.push(k);
        }
        Self {
            words,
            before,
            knots,
            duration,
        }
    }
    fn plan(&self, i: usize, dir: Dir, ratio: f64, compact: bool) -> Option<Plan> {
        let w = self.words.get(i)?;
        if w.width_px <= 0. || self.duration <= 0. {
            return None;
        }
        let fade = w.height_px * ratio;
        let full = w.width_px + 2. * w.padding_px;
        let aspect = 2. + fade / full.max(1e-6);
        let relative = fade / full.max(1e-6) / aspect;
        let left = (1. - relative) * 0.5;
        let initial = -self.before[i] - w.width_px - w.padding_px - 2. * fade;
        let low = -(full + fade);
        let x = |k: &Knot| initial + k.travel + k.fade * fade;
        let clamp = |v: f64| {
            let p = v.min(0.).max(low);
            if dir == Dir::Rtl { -p } else { p }
        };
        let mut frames = vec![];
        let (mut last_x, mut last_t) = (initial, 0.);
        let mut push = |k: &Knot| {
            let v = x(k);
            let t = k.phase.clamp(0., 1.);
            let dx = v - last_x;
            let rate = if dx == 0. {
                0.
            } else {
                ((t - last_t) / dx).abs()
            };
            for edge in [low, 0.] {
                if v > edge && last_x < edge {
                    frames.push(Frame {
                        offset: last_t + (last_x - edge).abs() * rate,
                        mask_offset_px: clamp(edge),
                    });
                }
            }
            frames.push(Frame {
                offset: t,
                mask_offset_px: clamp(v),
            });
            last_t = t;
            last_x = v;
        };
        let n = self.knots.len();
        if compact {
            let lo = self.knots.partition_point(|k| x(k) < low).saturating_sub(1);
            let hi = (self.knots.partition_point(|k| x(k) <= 0.) + 1).min(n);
            let end = self.knots.partition_point(|k| k.phase < 1.).min(n - 1);
            let mut indices = Vec::with_capacity(hi.saturating_sub(lo) + 5);
            indices.extend(lo..hi);
            indices.extend([0, end.saturating_sub(1), end, n.saturating_sub(2), n - 1]);
            indices.sort_unstable();
            indices.dedup();
            for j in indices {
                push(&self.knots[j]);
            }
        } else {
            self.knots.iter().for_each(push);
        }
        let mut prev = 0.;
        for f in &mut frames {
            f.offset = f.offset.max(prev).clamp(0., 1.);
            prev = f.offset
        }
        if let Some(f) = frames.last_mut()
            && (f.offset - 1.).abs() < 1e-9
        {
            f.mask_offset_px = 0.
        } else {
            frames.push(Frame {
                offset: 1.,
                mask_offset_px: 0.,
            })
        }
        Some(Plan {
            total_aspect: aspect,
            fade_width_px: fade,
            full_width_px: full,
            left_gradient_stop: left,
            right_gradient_stop: left + relative,
            duration_ms: self.duration,
            direction: dir,
            keyframes: frames,
        })
    }
}
/// Dense single-word keyframes, including timing-only holds, for existing consumers.
pub fn build_karaoke_mask_plan(
    words: &[Word],
    word_index: usize,
    line_start_sec: f64,
    line_end_sec: f64,
    direction: Dir,
    fade_width_ratio: f64,
) -> Option<Plan> {
    Line::new(words, line_start_sec, line_end_sec).plan(
        word_index,
        direction,
        fade_width_ratio,
        false,
    )
}
/// Measured masks for the whole line. Flat off-word intervals need no per-word
/// per-syllable copies; sampling is identical, including rests and the final fill.
pub fn build_karaoke_line_mask_plans(
    words: &[Word],
    line_start_sec: f64,
    line_end_sec: f64,
    direction: Dir,
    fade_width_ratio: f64,
) -> Vec<Option<Plan>> {
    let line = Line::new(words, line_start_sec, line_end_sec);
    let monotonic =
        fade_width_ratio >= 0. && words.iter().all(|w| w.width_px >= 0. && w.height_px >= 0.);
    (0..words.len())
        .map(|i| line.plan(i, direction, fade_width_ratio, monotonic))
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zero_duration_punctuation_does_not_delay_the_next_syllable() {
        let word = |time_sec, end_time_sec| Word {
            time_sec,
            end_time_sec,
            width_px: 32.,
            height_px: 40.,
            padding_px: 8.,
        };
        let plain = [word(0., 1.), word(1.5, 2.5), word(2.5, 3.)];
        let punctuated = [plain[0], word(1., 1.), word(1., 1.), plain[1], plain[2]];
        for direction in [Dir::Ltr, Dir::Rtl] {
            let control = build_karaoke_line_mask_plans(&plain, 0., 3., direction, 0.2);
            let actual = build_karaoke_line_mask_plans(&punctuated, 0., 3., direction, 0.2);
            for ms in [1500., 2000., 2450., 2750.] {
                let expected = control[1].as_ref().unwrap().mask_offset_at_ms(ms);
                let got = actual[3].as_ref().unwrap().mask_offset_at_ms(ms);
                assert!(
                    (expected - got).abs() < 1e-6,
                    "at {ms}ms: expected {expected}, got {got}"
                );
            }
        }
    }

    #[test]
    fn punctuation_jumps_at_the_shared_boundary_in_both_mask_paths() {
        let word = |time_sec, end_time_sec, width_px| Word {
            time_sec,
            end_time_sec,
            width_px,
            height_px: 40.,
            padding_px: 8.,
        };
        let words = [
            word(10., 11., 32.),
            word(11., 11., 12.),
            word(11., 11., 24.),
            word(11., 12., 32.),
            word(12., 12., 16.),
        ];
        for dir in [Dir::Ltr, Dir::Rtl] {
            let compact = build_karaoke_line_mask_plans(&words, 10., 12., dir, 0.2);
            for i in [3, 4] {
                let dense = build_karaoke_mask_plan(&words, i, 10., 12., dir, 0.2).unwrap();
                for plan in [&dense, compact[i].as_ref().unwrap()] {
                    if i == 3 {
                        assert_eq!(plan.mask_offset_at_ms(999.).abs(), 56.);
                        assert_eq!(plan.mask_offset_at_ms(1000.).abs(), 44.);
                        assert_eq!(plan.mask_offset_at_ms(1500.).abs(), 28.);
                    }
                    assert_eq!(plan.mask_offset_at_ms(2000.), 0.);
                }
            }
        }
    }

    #[test]
    fn compact_masks_follow_dense_keyframes_in_both_directions() {
        for dir in [Dir::Ltr, Dir::Rtl] {
            let words = (0..150)
                .map(|i| {
                    let t = i as f64 / 3.;
                    Word {
                        time_sec: t,
                        end_time_sec: t + if i % 9 == 0 {
                            0.
                        } else if i % 5 == 0 {
                            0.7
                        } else {
                            0.23
                        },
                        width_px: if i % 17 == 0 {
                            0.
                        } else {
                            8. + f64::from(i % 13)
                        },
                        padding_px: 4. + f64::from(i % 3),
                        height_px: 18. + f64::from(i % 11),
                    }
                })
                .collect::<Vec<_>>();
            for end in [49., 53.] {
                let masks = build_karaoke_line_mask_plans(&words, 0., end, dir, 0.5);
                let mut total = 0;
                for (i, new) in masks.iter().enumerate() {
                    let old = build_karaoke_mask_plan(&words, i, 0., end, dir, 0.5);
                    assert_eq!(new.is_some(), old.is_some());
                    if let Some((a, b)) = new.as_ref().zip(old.as_ref()) {
                        total += a.keyframes.len();
                        for t in b
                            .keyframes
                            .iter()
                            .map(|f| f.offset * b.duration_ms)
                            .chain((0..110).map(|s| s as f64 * b.duration_ms / 109.))
                        {
                            assert!(
                                (a.mask_offset_at_ms(t) - b.mask_offset_at_ms(t)).abs() < 1e-7,
                                "{i} at {t}"
                            )
                        }
                    }
                }
                assert!(total < words.len() * 15);
            }
        }
    }
}
