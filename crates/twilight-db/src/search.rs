//! Full-text search (FTS5 trigram + 1–2 char `instr()` fallback), `SymSpellIndex`
//! typo correction, and BM25 + field-boost relevance scoring.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params_from_iter};

use crate::error::DbResult;
use crate::pinyin::get_pinyin_initials;

/// Exact field boost weights matching `FIELD_BOOST` in `src/shared/searchRelevance.ts`.
pub const FIELD_BOOST_TITLE: f64 = 5.0;
/// Field boost for track artist.
pub const FIELD_BOOST_ARTIST: f64 = 3.0;
/// Field boost for title Pinyin initials.
pub const FIELD_BOOST_TITLE_INITIALS: f64 = 2.0;
/// Field boost for album title.
pub const FIELD_BOOST_ALBUM: f64 = 1.5;
/// Field boost for artist Pinyin initials.
pub const FIELD_BOOST_ARTIST_INITIALS: f64 = 1.4;
/// Field boost for album Pinyin initials.
pub const FIELD_BOOST_ALBUM_INITIALS: f64 = 1.0;
/// Field boost for file name.
pub const FIELD_BOOST_FILE_NAME: f64 = 0.5;

/// Average field lengths used for BM25 length normalization.
pub const FIELD_AVG_LEN_TITLE: f64 = 10.0;
/// Average field length for artist.
pub const FIELD_AVG_LEN_ARTIST: f64 = 8.0;
/// Average field length for album.
pub const FIELD_AVG_LEN_ALBUM: f64 = 12.0;
/// Average field length for Pinyin initials.
pub const FIELD_AVG_LEN_INITIALS: f64 = 5.0;
/// Average field length for file names.
pub const FIELD_AVG_LEN_FILE_NAME: f64 = 14.0;

/// BM25 term-saturation constant (`BM25_K1`).
pub const BM25_K1: f64 = 1.2;
/// BM25 length-normalization constant (`BM25_B`).
pub const BM25_B: f64 = 0.2;
/// Multiplicative bonus for contiguous multi-token / exact phrase matches (`PHRASE_COMPOUND_RATE`).
pub const PHRASE_COMPOUND_RATE: f64 = 1.05;

/// SymSpell configuration limits matching `src/shared/searchRelevance.ts`.
pub const SYMSPELL_MAX_EDIT_DISTANCE: usize = 2;
/// SymSpell dictionary key prefix limit.
pub const SYMSPELL_PREFIX_LENGTH: usize = 7;
/// Maximum retained unigram frequencies in `SymSpellIndex`.
pub const SYMSPELL_MAX_UNIGRAMS: usize = 50_000;
/// Maximum retained bigram frequencies in `SymSpellIndex`.
pub const SYMSPELL_MAX_BIGRAMS: usize = 50_000;
/// Stop words excluded from fuzzy SymSpell correction expansion.
pub const STOP_WORDS: [&str; 5] = ["the", "and", "for", "with", "from"];

/// Normalizes text for search matching (`normalizeSearchText` in `src/shared/trackSearchText.ts`):
/// lowercases and keeps only Unicode letters and numbers.
pub fn normalize_search_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        for lc in ch.to_lowercase() {
            if lc.is_alphanumeric() {
                out.push(lc);
            }
        }
    }
    out
}

/// Splits raw text into normalized search tokens preserving word boundaries.
pub fn tokenize_search_text(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in raw.chars() {
        let mut is_alnum = false;
        for lc in ch.to_lowercase() {
            if lc.is_alphanumeric() {
                current.push(lc);
                is_alnum = true;
            }
        }
        if !is_alnum && !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

#[inline]
fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
    )
}

/// Returns the allowed SymSpell edit distance tolerance (`getMaxSymSpellTolerance`).
pub fn get_max_symspell_tolerance(token: &str) -> usize {
    let char_len = token.chars().count();
    if char_len <= 2 || token.chars().all(|c| c.is_ascii_digit()) || token.chars().any(is_cjk_char)
    {
        0
    } else if char_len <= 5 {
        1
    } else {
        SYMSPELL_MAX_EDIT_DISTANCE
    }
}

/// Computes restricted Damerau-Levenshtein (Optimal String Alignment) distance over Unicode
/// scalar values, matching `damerauLevenshteinDistance`.
pub fn damerau_levenshtein_distance(a: &str, b: &str, max_distance: usize) -> usize {
    let s1: Vec<char> = a.chars().collect();
    let s2: Vec<char> = b.chars().collect();
    let n = s1.len();
    let m = s2.len();
    if n.abs_diff(m) > max_distance {
        return max_distance + 1;
    }
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }

    let stride = m + 1;
    let mut dp = vec![0usize; (n + 1) * stride];
    for i in 0..=n {
        dp[i * stride] = i;
    }
    for j in 0..=m {
        dp[j] = j;
    }

    for i in 1..=n {
        let mut row_min = usize::MAX;
        for j in 1..=m {
            let cost = usize::from(s1[i - 1] != s2[j - 1]);
            let mut val = (dp[(i - 1) * stride + j] + 1)
                .min(dp[i * stride + (j - 1)] + 1)
                .min(dp[(i - 1) * stride + (j - 1)] + cost);
            if i > 1 && j > 1 && s1[i - 1] == s2[j - 2] && s1[i - 2] == s2[j - 1] {
                val = val.min(dp[(i - 2) * stride + (j - 2)] + 1);
            }
            dp[i * stride + j] = val;
            row_min = row_min.min(val);
        }
        if row_min > max_distance {
            return max_distance + 1;
        }
    }
    dp[n * stride + m]
}

/// Prepared query representation cached before scoring candidate tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedSearchQuery {
    /// Original trimmed query string.
    pub raw: String,
    /// Whitespace-stripped alphanumeric normalized phrase.
    pub normalized_phrase: String,
    /// Lowercased normalized tokens.
    pub tokens: Vec<String>,
}

impl PreparedSearchQuery {
    /// Parses a user query string into a [`PreparedSearchQuery`].
    pub fn prepare(raw: &str) -> Self {
        let trimmed = raw.trim().to_string();
        let normalized_phrase = normalize_search_text(&trimmed);
        let tokens = tokenize_search_text(&trimmed);
        Self {
            raw: trimmed,
            normalized_phrase,
            tokens,
        }
    }
}

/// Prepared normalized fields + Pinyin initials for a single track candidate.
#[derive(Debug, Clone)]
pub struct PreparedSearchFields {
    /// Raw track title.
    pub title: String,
    /// Raw track artist.
    pub artist: String,
    /// Raw track album.
    pub album: String,
    /// Raw file name.
    pub file_name: String,
    /// Normalized alphanumeric title.
    pub norm_title: String,
    /// Normalized alphanumeric artist.
    pub norm_artist: String,
    /// Normalized alphanumeric album.
    pub norm_album: String,
    /// Normalized alphanumeric file name.
    pub norm_file_name: String,
    /// Lowercase Pinyin initials of title.
    pub title_initials: String,
    /// Lowercase Pinyin initials of artist.
    pub artist_initials: String,
    /// Lowercase Pinyin initials of album.
    pub album_initials: String,
    /// Number of recorded plays (popularity signal).
    pub play_count: i64,
    /// Whether the track is currently favorited.
    pub is_favorite: bool,
}

impl PreparedSearchFields {
    /// Constructs [`PreparedSearchFields`] from raw metadata columns.
    pub fn from_metadata(
        title: &str,
        artist: &str,
        album: &str,
        file_name: &str,
        pinyin_title: Option<&str>,
        pinyin_artist: Option<&str>,
        pinyin_album: Option<&str>,
        play_count: i64,
        is_favorite: bool,
    ) -> Self {
        Self {
            title: title.to_string(),
            artist: artist.to_string(),
            album: album.to_string(),
            file_name: file_name.to_string(),
            norm_title: normalize_search_text(title),
            norm_artist: normalize_search_text(artist),
            norm_album: normalize_search_text(album),
            norm_file_name: normalize_search_text(file_name),
            title_initials: pinyin_title
                .map(str::to_string)
                .unwrap_or_else(|| get_pinyin_initials(title)),
            artist_initials: pinyin_artist
                .map(str::to_string)
                .unwrap_or_else(|| get_pinyin_initials(artist)),
            album_initials: pinyin_album
                .map(str::to_string)
                .unwrap_or_else(|| get_pinyin_initials(album)),
            play_count: play_count.max(0),
            is_favorite,
        }
    }
}

#[inline]
fn bm25_field_score(tf: f64, doc_len: f64, avg_len: f64, boost: f64) -> f64 {
    if tf <= 0.0 || doc_len <= 0.0 {
        return 0.0;
    }
    let denom = tf + BM25_K1 * (1.0 - BM25_B + BM25_B * (doc_len / avg_len.max(1.0)));
    boost * ((tf * (BM25_K1 + 1.0)) / denom.max(0.001))
}

fn count_substring_occurrences(haystack: &str, needle: &str) -> usize {
    if needle.is_empty() || haystack.len() < needle.len() {
        return 0;
    }
    let mut count = 0usize;
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(needle) {
        count += 1;
        start += pos + needle.len();
    }
    count
}

fn score_single_field(
    raw_field: &str,
    norm_field: &str,
    tokens: &[String],
    phrase: &str,
    avg_len: f64,
    boost: f64,
) -> f64 {
    if norm_field.is_empty() || tokens.is_empty() {
        return 0.0;
    }
    let doc_len = norm_field.chars().count() as f64;
    let lower_raw = raw_field.to_lowercase();
    let mut matched_tokens = 0usize;
    let mut score = 0.0;

    for tok in tokens {
        let tf = count_substring_occurrences(norm_field, tok) as f64;
        if tf > 0.0 {
            matched_tokens += 1;
            let mut token_score = bm25_field_score(tf, doc_len, avg_len, boost);
            if norm_field == tok || lower_raw.trim() == tok {
                token_score *= 1.45;
            } else if norm_field.starts_with(tok) || lower_raw.starts_with(tok) {
                token_score *= 1.22;
            }
            score += token_score;
        }
    }

    if matched_tokens == 0 {
        return 0.0;
    }
    if tokens.len() > 1 && !phrase.is_empty() && norm_field.contains(phrase) {
        score *= PHRASE_COMPOUND_RATE * 1.15;
    } else if matched_tokens == tokens.len() && tokens.len() > 1 {
        score *= PHRASE_COMPOUND_RATE;
    }
    score
}

/// Scores a single candidate track against [`PreparedSearchQuery`] using BM25 length
/// normalization, field boosts, exact/prefix multipliers, phrase compounding, and
/// play-count / favorite popularity signals.
pub fn score_prepared_search_relevance(
    query: &PreparedSearchQuery,
    fields: &PreparedSearchFields,
) -> f64 {
    if query.normalized_phrase.is_empty() && query.tokens.is_empty() {
        return 0.0;
    }
    let phrase = &query.normalized_phrase;
    let tokens = if query.tokens.is_empty() {
        vec![phrase.clone()]
    } else {
        query.tokens.clone()
    };

    let mut total = 0.0;
    total += score_single_field(
        &fields.title,
        &fields.norm_title,
        &tokens,
        phrase,
        FIELD_AVG_LEN_TITLE,
        FIELD_BOOST_TITLE,
    );
    total += score_single_field(
        &fields.artist,
        &fields.norm_artist,
        &tokens,
        phrase,
        FIELD_AVG_LEN_ARTIST,
        FIELD_BOOST_ARTIST,
    );
    total += score_single_field(
        &fields.title_initials,
        &fields.title_initials,
        &tokens,
        phrase,
        FIELD_AVG_LEN_INITIALS,
        FIELD_BOOST_TITLE_INITIALS,
    );
    total += score_single_field(
        &fields.album,
        &fields.norm_album,
        &tokens,
        phrase,
        FIELD_AVG_LEN_ALBUM,
        FIELD_BOOST_ALBUM,
    );
    total += score_single_field(
        &fields.artist_initials,
        &fields.artist_initials,
        &tokens,
        phrase,
        FIELD_AVG_LEN_INITIALS,
        FIELD_BOOST_ARTIST_INITIALS,
    );
    total += score_single_field(
        &fields.album_initials,
        &fields.album_initials,
        &tokens,
        phrase,
        FIELD_AVG_LEN_INITIALS,
        FIELD_BOOST_ALBUM_INITIALS,
    );
    total += score_single_field(
        &fields.file_name,
        &fields.norm_file_name,
        &tokens,
        phrase,
        FIELD_AVG_LEN_FILE_NAME,
        FIELD_BOOST_FILE_NAME,
    );

    if total <= 0.0 {
        return 0.0;
    }

    // Cross-field coverage bonus when query tokens span multiple fields (e.g. "Artist Title")
    let combined_norm = format!(
        "{} {} {} {} {} {} {}",
        fields.norm_title,
        fields.norm_artist,
        fields.norm_album,
        fields.title_initials,
        fields.artist_initials,
        fields.album_initials,
        fields.norm_file_name
    );
    let covered = tokens
        .iter()
        .filter(|tok| combined_norm.contains(tok.as_str()))
        .count();
    if covered == tokens.len() && tokens.len() > 1 {
        total *= PHRASE_COMPOUND_RATE;
    } else if covered < tokens.len() {
        total *= 0.35 + 0.65 * (covered as f64 / tokens.len() as f64);
    }

    if fields.is_favorite {
        total += 0.35;
    }
    if fields.play_count > 0 {
        total += (1.0 + fields.play_count as f64).ln() * 0.12;
    }
    total
}

/// SymSpell typo correction and bigram Viterbi query suggestion engine matching
/// `SymSpellIndex` in `src/shared/searchRelevance.ts`.
#[derive(Debug, Default, Clone)]
pub struct SymSpellIndex {
    unigrams: HashMap<String, u64>,
    bigrams: HashMap<(String, String), u64>,
    deletes: HashMap<String, Vec<String>>,
    total_unigram_count: u64,
}

/// Ranked spelling suggestion produced by [`SymSpellIndex::suggest_queries`].
#[derive(Debug, Clone, PartialEq)]
pub struct QuerySuggestion {
    /// Suggested corrected query string.
    pub query: String,
    /// Aggregate Damerau-Levenshtein edit distance across tokens.
    pub edit_distance: usize,
    /// Beam log-probability / frequency score.
    pub score: f64,
}

impl SymSpellIndex {
    /// Creates an empty [`SymSpellIndex`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Indexes all tokens from a single corpus string (such as a track title, artist, or album).
    pub fn index_text(&mut self, raw: &str, weight: u64) {
        let tokens = tokenize_search_text(raw);
        let step = weight.max(1);
        for tok in &tokens {
            if tok.chars().count() < 2 {
                continue;
            }
            if !self.unigrams.contains_key(tok) && self.unigrams.len() >= SYMSPELL_MAX_UNIGRAMS {
                continue;
            }
            let is_new = !self.unigrams.contains_key(tok);
            *self.unigrams.entry(tok.clone()).or_insert(0) += step;
            self.total_unigram_count += step;
            if is_new {
                self.add_deletes_for_term(tok);
            }
        }
        for pair in tokens.windows(2) {
            if pair[0].chars().count() < 2 || pair[1].chars().count() < 2 {
                continue;
            }
            let key = (pair[0].clone(), pair[1].clone());
            if !self.bigrams.contains_key(&key) && self.bigrams.len() >= SYMSPELL_MAX_BIGRAMS {
                continue;
            }
            *self.bigrams.entry(key).or_insert(0) += step;
        }
    }

    fn add_deletes_for_term(&mut self, term: &str) {
        let prefix: String = term.chars().take(SYMSPELL_PREFIX_LENGTH).collect();
        let mut generated = HashSet::new();
        generate_deletes(&prefix, SYMSPELL_MAX_EDIT_DISTANCE, &mut generated);
        generated.insert(prefix);
        for del in generated {
            self.deletes.entry(del).or_default().push(term.to_string());
        }
    }

    /// Looks up candidate terms within the token's allowed edit distance (`0..=2`).
    pub fn lookup_token(&self, token: &str) -> Vec<(String, usize, u64)> {
        let norm = normalize_search_text(token);
        if norm.is_empty() {
            return Vec::new();
        }
        if STOP_WORDS.contains(&norm.as_str()) {
            let freq = self.unigrams.get(&norm).copied().unwrap_or(1);
            return vec![(norm, 0, freq)];
        }
        let max_dist = get_max_symspell_tolerance(&norm);
        if max_dist == 0 {
            return self
                .unigrams
                .get(&norm)
                .map(|&freq| vec![(norm, 0, freq)])
                .unwrap_or_default();
        }

        let mut seen: HashSet<String> = HashSet::new();
        let mut results: Vec<(String, usize, u64)> = Vec::new();
        if let Some(&freq) = self.unigrams.get(&norm) {
            seen.insert(norm.clone());
            results.push((norm.clone(), 0, freq));
        }

        let prefix: String = norm.chars().take(SYMSPELL_PREFIX_LENGTH).collect();
        let mut probes = HashSet::new();
        generate_deletes(&prefix, max_dist, &mut probes);
        probes.insert(prefix);

        for probe in probes {
            if let Some(bucket) = self.deletes.get(&probe) {
                for cand in bucket {
                    if !seen.insert(cand.clone()) {
                        continue;
                    }
                    let dist = damerau_levenshtein_distance(&norm, cand, max_dist);
                    if dist <= max_dist
                        && let Some(&freq) = self.unigrams.get(cand)
                    {
                        results.push((cand.clone(), dist, freq));
                    }
                }
            }
        }

        results.sort_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.0.cmp(&b.0))
        });
        results.truncate(5);
        results
    }

    /// Suggests corrected queries via bigram Viterbi beam search (`beam_width = 8`, `top <= 10`).
    pub fn suggest_queries(&self, raw_query: &str) -> Vec<QuerySuggestion> {
        let tokens = tokenize_search_text(raw_query);
        if tokens.is_empty() || self.total_unigram_count == 0 {
            return Vec::new();
        }

        #[derive(Clone)]
        struct BeamState {
            tokens: Vec<String>,
            edits: usize,
            score: f64,
        }

        let mut beam = vec![BeamState {
            tokens: Vec::with_capacity(tokens.len()),
            edits: 0,
            score: 0.0,
        }];

        let denom = self.total_unigram_count as f64 + 1.0;
        for tok in &tokens {
            let mut candidates = self.lookup_token(tok);
            if candidates.is_empty() {
                candidates.push((tok.clone(), 0, 1));
            }
            let mut next_beam = Vec::with_capacity(beam.len() * candidates.len());
            for state in &beam {
                for (cand_tok, dist, freq) in &candidates {
                    let unigram_logp = ((*freq as f64 + 0.5) / denom).ln();
                    let bigram_bonus = state
                        .tokens
                        .last()
                        .and_then(|prev| self.bigrams.get(&(prev.clone(), cand_tok.clone())))
                        .map(|&bg| (bg as f64 + 1.0).ln() * 1.25)
                        .unwrap_or(0.0);
                    let edit_penalty = (*dist as f64) * 3.5;
                    let mut next_tokens = state.tokens.clone();
                    next_tokens.push(cand_tok.clone());
                    next_beam.push(BeamState {
                        tokens: next_tokens,
                        edits: state.edits + *dist,
                        score: state.score + unigram_logp + bigram_bonus - edit_penalty,
                    });
                }
            }
            next_beam.sort_by(|a, b| b.score.total_cmp(&a.score));
            next_beam.truncate(8);
            beam = next_beam;
        }

        let norm_input = tokens.join(" ");
        let mut suggestions: Vec<QuerySuggestion> = beam
            .into_iter()
            .filter_map(|state| {
                let q = state.tokens.join(" ");
                if q == norm_input && state.edits == 0 {
                    return None;
                }
                Some(QuerySuggestion {
                    query: q,
                    edit_distance: state.edits,
                    score: state.score,
                })
            })
            .collect();
        suggestions.sort_by(|a, b| {
            a.edit_distance
                .cmp(&b.edit_distance)
                .then_with(|| b.score.total_cmp(&a.score))
        });
        suggestions.truncate(10);
        suggestions
    }
}

fn generate_deletes(word: &str, max_dist: usize, out: &mut HashSet<String>) {
    if max_dist == 0 {
        return;
    }
    let chars: Vec<char> = word.chars().collect();
    if chars.len() <= 1 {
        return;
    }
    for skip in 0..chars.len() {
        let mut deleted = String::with_capacity(word.len());
        for (idx, &ch) in chars.iter().enumerate() {
            if idx != skip {
                deleted.push(ch);
            }
        }
        if out.insert(deleted.clone()) && max_dist > 1 {
            generate_deletes(&deleted, max_dist - 1, out);
        }
    }
}

/// Escapes a query literal for safe double-quoted `FTS5` trigram `MATCH` queries.
pub fn escape_fts5_phrase(term: &str) -> String {
    format!("\"{}\"", term.replace('"', "\"\""))
}

/// Queries SQLite candidate `rowid_seq` values using `tracks_fts` trigram index when all tokens
/// contain `>= 3` characters, automatically falling back to case-insensitive `instr()` filtering
/// for 1–2 character tokens (`Z`, `陈`, `AI`, etc.).
pub fn query_search_candidate_rowids(
    conn: &Connection,
    query: &str,
    limit: usize,
) -> DbResult<Vec<i64>> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let raw_terms: Vec<&str> = trimmed.split_whitespace().collect();
    if raw_terms.is_empty() {
        return Ok(Vec::new());
    }

    let mut fts_terms = Vec::new();
    let mut short_terms = Vec::new();
    for term in &raw_terms {
        let char_count = term.chars().count();
        if char_count >= 3 {
            fts_terms.push(escape_fts5_phrase(term));
        } else if char_count > 0 {
            short_terms.push(term.to_lowercase());
        }
    }

    let mut sql = String::from("SELECT t.rowid_seq FROM tracks t ");
    let mut params: Vec<rusqlite::types::Value> = Vec::new();
    let mut clauses: Vec<String> = Vec::new();

    if !fts_terms.is_empty() {
        sql.push_str("JOIN tracks_fts ON tracks_fts.rowid = t.rowid_seq ");
        clauses.push("tracks_fts MATCH ?".to_string());
        params.push(rusqlite::types::Value::from(fts_terms.join(" ")));
    }
    for sterm in short_terms {
        clauses.push(
            "instr(lower(t.title || ' ' || t.artist || ' ' || t.album || ' ' || t.pinyin_title || ' ' || t.pinyin_artist || ' ' || t.pinyin_album || ' ' || t.file_name || ' ' || t.genre), ?) > 0"
                .to_string(),
        );
        params.push(rusqlite::types::Value::from(sterm));
    }

    if !clauses.is_empty() {
        sql.push_str("WHERE ");
        sql.push_str(&clauses.join(" AND "));
        sql.push(' ');
    }
    sql.push_str("ORDER BY t.play_count DESC, t.rowid_seq ASC LIMIT ?");
    params.push(rusqlite::types::Value::from(limit.max(1) as i64));

    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(params_from_iter(params), |r| r.get::<_, i64>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
