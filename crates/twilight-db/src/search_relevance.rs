//! Source-compatible unified music matching and ranking (14834fe4 searchRelevance.ts).
//! Keep UTF-16 lengths and score components: Chromium and the Core expose this ordering.
use crate::pinyin::get_pinyin_initials;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn normalize(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
pub fn words(value: &str) -> Vec<String> {
    value
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
fn len(value: &str) -> usize {
    value.encode_utf16().count()
}
fn round4(value: f64) -> f64 {
    (value * 10_000. + 0.5).floor() / 10_000.
}
fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    pub raw: String,
    pub full_normalized: String,
    pub tokens: Vec<String>,
    pub is_multi_token: bool,
    pub typo_penalty_factor: f64,
}
impl Query {
    pub fn new(raw: &str) -> Self {
        let raw = raw.trim().to_owned();
        let tokens: Vec<_> = raw
            .split_whitespace()
            .map(normalize)
            .filter(|s| !s.is_empty())
            .collect();
        Self {
            full_normalized: normalize(&raw),
            is_multi_token: tokens.len() >= 2,
            tokens,
            raw,
            typo_penalty_factor: 1.,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Fields {
    pub normalized: [String; 7], // title, artist, album, title/artist/album initials, file name
    pub words: [Vec<String>; 3],
}
impl Fields {
    pub fn new(title: &str, artist: &str, album: &str, file: &str) -> Self {
        Self {
            normalized: [
                normalize(title),
                normalize(artist),
                normalize(album),
                get_pinyin_initials(title),
                get_pinyin_initials(artist),
                get_pinyin_initials(album),
                normalize(file),
            ],
            words: [words(title), words(artist), words(album)],
        }
    }
    pub fn from_track(track: &Value) -> Self {
        let mut fields = Self::new(
            text(track, "title"),
            text(track, "artist"),
            text(track, "album"),
            text(track, "fileName"),
        );
        for (index, key) in [
            "normTitle",
            "normArtist",
            "normAlbum",
            "titleInitials",
            "artistInitials",
            "albumInitials",
            "normFileName",
        ]
        .iter()
        .enumerate()
        {
            if let Some(value) = track[*key].as_str() {
                fields.normalized[index] = value.into();
            }
        }
        fields
    }
    fn token_matches(&self, token: &str, file_name: bool) -> bool {
        !token.is_empty()
            && self.normalized[..if file_name { 7 } else { 6 }]
                .iter()
                .any(|field| field.contains(token))
    }
    pub fn matches(&self, query: &Query, file_name: bool) -> bool {
        !query.full_normalized.is_empty()
            && (self.token_matches(&query.full_normalized, file_name)
                || query.is_multi_token
                    && query
                        .tokens
                        .iter()
                        .all(|token| self.token_matches(token, file_name)))
    }
    fn longest_run(&self, tokens: &[String]) -> usize {
        let mut longest = 0;
        for words in &self.words {
            for start in 0..tokens.len() {
                for word in 0..words.len() {
                    let mut run = 0;
                    while start + run < tokens.len()
                        && word + run < words.len()
                        && words[word + run].starts_with(&tokens[start + run])
                    {
                        run += 1;
                    }
                    longest = longest.max(run);
                }
            }
        }
        for field in &self.normalized[..3] {
            for start in 0..tokens.len() {
                let mut joined = tokens[start].clone();
                for (end, token) in tokens.iter().enumerate().skip(start + 1) {
                    joined.push_str(token);
                    if end - start + 1 > longest && field.contains(&joined) {
                        longest = end - start + 1;
                    }
                }
            }
        }
        longest
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signals {
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub banned: bool,
    #[serde(default)]
    pub play_count: f64,
    #[serde(default)]
    pub last_played: f64,
}
impl Signals {
    pub fn from_track(track: &Value) -> Self {
        Self {
            favorite: track["favorite"] == true || track["favorite"] == 1,
            banned: track["banned"] == true || track["banned"] == 1,
            play_count: track["playCount"].as_f64().unwrap_or(0.),
            last_played: track["lastPlayed"].as_f64().unwrap_or(0.),
        }
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub exact: f64,
    pub prefix: f64,
    pub phrase: f64,
    pub fts_bm25: f64,
    pub favorite: f64,
    pub play_count: f64,
    pub typo_penalty_factor: f64,
    pub total: f64,
}

fn token_bm25(field: &str, token: &str, average: f64, boost: f64) -> f64 {
    if field.is_empty() || token.is_empty() || !field.contains(token) {
        return 0.;
    }
    let coverage = (len(token) as f64 / len(field).max(1) as f64).min(1.);
    let tf = field.matches(token).take(3).count() as f64;
    let saturation = tf * 2.2 / (tf + 1.2 * (0.8 + 0.2 * len(field) as f64 / average));
    saturation * coverage * boost * 10.
}
fn field_bm25(field: &str, query: &Query, average: f64, boost: f64) -> f64 {
    if field.contains(&query.full_normalized) {
        token_bm25(field, &query.full_normalized, average, boost)
    } else if query.is_multi_token {
        query
            .tokens
            .iter()
            .map(|token| token_bm25(field, token, average, boost))
            .sum()
    } else {
        0.
    }
}

pub fn score(fields: &Fields, query: &Query, file_name: bool, signals: &Signals) -> Score {
    let mut result = Score {
        typo_penalty_factor: query.typo_penalty_factor,
        ..Default::default()
    };
    if !fields.matches(query, file_name) {
        return result;
    }
    let q = &query.full_normalized;
    let n = &fields.normalized;
    for (index, exact, contains, word, prefix, word_prefix) in [
        (0, 500., 100., 180., 250., 120.),
        (1, 300., 55., 110., 150., 75.),
        (2, 80., 25., 40., 45., 25.),
    ] {
        if n[index] == *q {
            result.exact += exact;
        } else if n[index].contains(q) {
            result.exact += contains;
        }
        if n[index] != *q && fields.words[index].contains(q) {
            result.exact += word;
        }
        if n[index] != *q && n[index].starts_with(q) {
            result.prefix += prefix;
        }
        if !n[index].starts_with(q)
            && !fields.words[index].contains(q)
            && fields.words[index].iter().any(|word| word.starts_with(q))
        {
            result.prefix += word_prefix;
        }
    }
    for (index, exact, prefix) in [(3, 65., 35.), (4, 50., 25.), (5, 35., 18.)] {
        if len(q) >= 2 && n[index] == *q {
            result.exact += exact;
        }
        if n[index] != *q && n[index].starts_with(q) {
            result.prefix += prefix;
        }
    }
    if file_name {
        if n[6] == *q {
            result.exact += 15.;
        } else if n[6].starts_with(q) {
            result.prefix += 8.;
        }
    }
    if query.is_multi_token {
        let mut exact_span = [false; 3];
        for start in 0..query.tokens.len() {
            let mut span = String::new();
            for token in &query.tokens[start..] {
                span.push_str(token);
                if span == *q {
                    continue;
                }
                for i in 0..3 {
                    if !n[i].is_empty() && span == n[i] {
                        exact_span[i] = true;
                    }
                }
            }
        }
        if exact_span[0] && exact_span[1] {
            result.exact += 450.;
        } else {
            for (i, bonus) in [220., 140., 60.].iter().enumerate() {
                if exact_span[i] && n[i] != *q {
                    result.exact += bonus;
                }
            }
        }
        if query
            .tokens
            .iter()
            .all(|t| fields.token_matches(t, file_name))
        {
            result.phrase += 160.;
            let cross = query.tokens.iter().enumerate().any(|(i, t)| {
                (n[0].contains(t) || n[3].contains(t))
                    && query
                        .tokens
                        .iter()
                        .enumerate()
                        .any(|(j, a)| i != j && (n[1].contains(a) || n[4].contains(a)))
            });
            if cross {
                result.phrase += 80.;
            }
        }
        let run = fields.longest_run(&query.tokens);
        if run >= 2 {
            result.phrase += ((1.05_f64.powi(run as i32) - 1.) * 200. + 0.5).floor();
        }
    }
    let mut field_scores = [
        (0, 10., 5.),
        (1, 8., 3.),
        (3, 5., 2.),
        (2, 12., 1.5),
        (4, 5., 1.4),
        (5, 5., 1.),
        (6, 14., 0.5),
    ]
    .into_iter()
    .filter(|(index, _, _)| *index != 6 || file_name)
    .map(|(index, average, boost)| field_bm25(&n[index], query, average, boost))
    .filter(|value| *value > 0.)
    .collect::<Vec<_>>();
    field_scores.sort_by(|a, b| b.total_cmp(a));
    result.fts_bm25 = round4(
        field_scores
            .iter()
            .enumerate()
            .map(|(i, value)| value * if i == 0 { 1. } else { 0.25 })
            .sum(),
    );
    result.favorite = if signals.banned {
        -200.
    } else if signals.favorite {
        80.
    } else {
        0.
    };
    result.play_count = round4(
        if signals.play_count > 0. {
            ((signals.play_count.ln_1p() * 1800. + 0.5).floor() / 100.).min(60.)
        } else {
            0.
        } + if signals.last_played > 0. { 15. } else { 0. },
    );
    result.total = round4(
        (result.exact + result.prefix + result.phrase + result.fts_bm25)
            * result.typo_penalty_factor
            + result.favorite
            + result.play_count,
    );
    result
}
