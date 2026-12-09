//! Bounded source SymSpell dictionary and bigram query correction.
use crate::{
    logical_tracks::id_order,
    pinyin::get_pinyin_initials,
    search_relevance::{normalize, words},
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
fn len(s: &str) -> usize {
    s.encode_utf16().count()
}
fn extended(c: char) -> bool {
    matches!(c as u32,0x3040..=0x30ff|0x3400..=0x4dbf|0x4e00..=0x9fff|0xf900..=0xfaff|0xac00..=0xd7af)
}
fn stop(s: &str) -> bool {
    matches!(s, "the" | "and" | "for" | "with" | "from")
}
pub fn tolerance(s: &str) -> usize {
    if s.is_empty()
        || len(s) <= 2
        || s.chars().any(extended)
        || s.chars().all(|c| c.is_ascii_digit())
    {
        0
    } else if len(s) <= 5 {
        1
    } else {
        2
    }
}
pub fn distance(a: &str, b: &str, max: usize) -> usize {
    let a = a.encode_utf16().collect::<Vec<_>>();
    let b = b.encode_utf16().collect::<Vec<_>>();
    if a == b {
        return 0;
    }
    if a.len().abs_diff(b.len()) > max {
        return max + 1;
    }
    if a.is_empty() {
        return b.len().min(max + 1);
    }
    if b.is_empty() {
        return a.len().min(max + 1);
    }
    let mut before = vec![0; b.len() + 1];
    let mut previous = (0..=b.len()).collect::<Vec<_>>();
    let mut current = vec![0; b.len() + 1];
    let mut previous_min = 0;
    for i in 1..=a.len() {
        current[0] = i;
        let mut row_min = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (previous[j] + 1)
                .min(current[j - 1] + 1)
                .min(previous[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(before[j - 2] + 1);
            }
            current[j] = v;
            row_min = row_min.min(v);
        }
        if row_min > max && previous_min > max {
            return max + 1;
        }
        previous_min = row_min;
        std::mem::swap(&mut before, &mut previous);
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()].min(max + 1)
}
fn deletes(word: &[u16], max: usize) -> HashSet<Vec<u16>> {
    let mut result = HashSet::from([word.to_vec()]);
    let mut current = vec![word.to_vec()];
    for _ in 0..max {
        let mut next = Vec::new();
        for item in current {
            if item.len() <= 1 {
                continue;
            }
            for i in 0..item.len() {
                let mut copy = item.clone();
                copy.remove(i);
                if result.insert(copy.clone()) {
                    next.push(copy);
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }
    result
}
#[derive(Debug, Clone, Default)]
pub struct Index {
    words: HashMap<String, u64>,
    deletes: HashMap<Vec<u16>, Vec<String>>,
    bigrams: HashMap<String, u64>,
}
#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub term: String,
    pub distance: usize,
    pub frequency: u64,
    pub score: f64,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Correction {
    pub original_query: String,
    pub corrected_query: String,
    pub tokens: Vec<String>,
    pub total_distance: usize,
    pub penalty_factor: f64,
}
impl Index {
    pub fn add_term(&mut self, term: &str, count: u64) {
        let word = normalize(term);
        if count == 0 || len(&word) < 3 || stop(&word) || tolerance(&word) == 0 {
            return;
        }
        if let Some(freq) = self.words.get_mut(&word) {
            *freq += count;
            return;
        }
        if self.words.len() >= 50_000 {
            return;
        }
        self.words.insert(word.clone(), count);
        let prefix = word.encode_utf16().take(7).collect::<Vec<_>>();
        for key in deletes(&prefix, 2) {
            self.deletes.entry(key).or_default().push(word.clone());
        }
    }
    pub fn add_text(&mut self, text: &str, weight: u64) {
        let mut eligible = Vec::new();
        for raw in words(text) {
            let word = normalize(&raw);
            if len(&word) >= 3 && !stop(&word) && tolerance(&word) > 0 {
                self.add_term(&word, weight);
                eligible.push(word);
            } else if len(&word) >= 2 && !word.chars().any(extended) {
                eligible.push(word);
            }
        }
        for pair in eligible.windows(2) {
            let key = format!("{} {}", pair[0], pair[1]);
            if let Some(freq) = self.bigrams.get_mut(&key) {
                *freq += weight;
            } else if self.bigrams.len() < 50_000 {
                self.bigrams.insert(key, weight);
            }
        }
        let initials = get_pinyin_initials(text);
        if len(&initials) >= 4 {
            self.add_term(&initials, weight);
        }
    }
    pub fn add_track(&mut self, title: &str, artist: &str, album: &str) {
        self.add_text(title, 3);
        self.add_text(artist, 2);
        self.add_text(album, 1);
    }
    pub fn lookup(&self, token: &str) -> Vec<Suggestion> {
        let word = normalize(token);
        if word.is_empty() {
            return Vec::new();
        }
        if let Some(freq) = self.words.get(&word) {
            return vec![Suggestion {
                term: word,
                distance: 0,
                frequency: *freq,
                score: 1.,
            }];
        }
        let max = tolerance(&word);
        if stop(&word) || max == 0 {
            return Vec::new();
        }
        let units = word.encode_utf16().collect::<Vec<_>>();
        let mut variants = deletes(&units[..units.len().min(7)], max);
        if units.len() > 7 {
            variants.extend(
                deletes(&units[..units.len().min(7 + max)], max)
                    .into_iter()
                    .filter(|v| v.len() <= 7),
            );
        }
        let mut candidates = HashSet::new();
        for variant in variants {
            if let Some(bucket) = self.deletes.get(&variant) {
                candidates.extend(bucket);
            }
        }
        let mut output = Vec::new();
        for candidate in candidates {
            if len(candidate).abs_diff(len(&word)) > max {
                continue;
            }
            let d = distance(&word, candidate, max);
            if d > max {
                continue;
            }
            let first = candidate.encode_utf16().next() == units.first().copied();
            if !first && d > 1 && len(&word) < 5 {
                continue;
            }
            let frequency = *self.words.get(candidate).unwrap_or(&1);
            let score = 0.78_f64.powi(d as i32)
                * if first { 1.15 } else { 1. }
                * (1. + (1. + frequency as f64).log10() * 0.15)
                / (1. + len(candidate).abs_diff(len(&word)) as f64 * 0.05);
            output.push(Suggestion {
                term: candidate.clone(),
                distance: d,
                frequency,
                score: (score * 10000. + 0.5).floor() / 10000.,
            });
        }
        output.sort_by(|a, b| {
            a.distance
                .cmp(&b.distance)
                .then(b.score.total_cmp(&a.score))
                .then(b.frequency.cmp(&a.frequency))
                .then_with(|| id_order(&a.term, &b.term))
        });
        output.truncate(10);
        output
    }
    pub fn suggest(&self, query: &str) -> Option<Correction> {
        let parts = query
            .split_whitespace()
            .map(normalize)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        if parts.is_empty() {
            return None;
        }
        let mut lists = Vec::new();
        for token in parts {
            let mut list = if stop(&token) || tolerance(&token) == 0 {
                vec![Suggestion {
                    frequency: *self.words.get(&token).unwrap_or(&0),
                    term: token,
                    distance: 0,
                    score: 1.,
                }]
            } else {
                self.lookup(&token)
            };
            if list.is_empty() {
                return None;
            }
            list.truncate(5);
            lists.push(list);
        }
        #[derive(Clone)]
        struct Beam {
            tokens: Vec<String>,
            distance: usize,
            score: f64,
        }
        let mut beam = lists[0]
            .iter()
            .map(|c| Beam {
                tokens: vec![c.term.clone()],
                distance: c.distance,
                score: c.score,
            })
            .collect::<Vec<_>>();
        for list in &lists[1..] {
            let mut next = Vec::new();
            for state in &beam {
                for c in list {
                    let freq = self
                        .bigrams
                        .get(&format!("{} {}", state.tokens.last().unwrap(), c.term))
                        .copied()
                        .unwrap_or(0);
                    let bonus = if freq > 0 {
                        1. + (1. + freq as f64).log10() * 1.5
                    } else {
                        1.
                    };
                    let mut tokens = state.tokens.clone();
                    tokens.push(c.term.clone());
                    next.push(Beam {
                        tokens,
                        distance: state.distance + c.distance,
                        score: state.score + c.score * bonus,
                    });
                }
            }
            next.sort_by(|a, b| {
                b.score
                    .total_cmp(&a.score)
                    .then(a.distance.cmp(&b.distance))
            });
            next.truncate(8);
            beam = next;
        }
        let best = beam.into_iter().next()?;
        if best.distance == 0 {
            return None;
        }
        Some(Correction {
            original_query: query.into(),
            corrected_query: best.tokens.join(" "),
            tokens: best.tokens,
            total_distance: best.distance,
            penalty_factor: 0.8_f64.powi(best.distance as i32),
        })
    }
}
