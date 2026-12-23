//! Canonical track, recording, album, artist, genre, CUE, and portable-path identity rules.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

/// Normalizes a track title or artist name for logical-track grouping:
/// NFKC -> trim -> lowercase -> collapse internal whitespace runs to `' '`.
pub fn normalize_logical_track_text(value: Option<&str>) -> String {
    let raw = value.unwrap_or("").trim();
    if raw.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(raw.len());
    let mut in_space = false;
    for ch in raw.nfkc() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                in_space = true;
            }
        } else {
            if in_space {
                out.push(' ');
                in_space = false;
            }
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

/// Computes the canonical `logical_track_key` (`logic:<title>::<artist>`, or `track_id` when
/// either normalized title or normalized artist is empty).
pub fn get_logical_track_key(track_id: &str, title: &str, artist: &str) -> String {
    let norm_title = normalize_logical_track_text(Some(title));
    let norm_artist = normalize_logical_track_text(Some(artist));
    if norm_title.is_empty() || norm_artist.is_empty() {
        track_id.to_string()
    } else {
        format!("logic:{norm_title}::{norm_artist}")
    }
}

/// Checks whether two durations (seconds) are compatible for logical-track grouping
/// (missing duration or within `8.0` seconds).
pub fn can_share_logical_track(left_duration: Option<f64>, right_duration: Option<f64>) -> bool {
    match (left_duration, right_duration) {
        (Some(l), Some(r)) if l.is_finite() && r.is_finite() && l > 0.0 && r > 0.0 => {
            (l - r).abs() <= 8.0
        }
        _ => true,
    }
}

fn contains_ascii_word(haystack_lower: &str, needle: &str) -> bool {
    let bytes = haystack_lower.as_bytes();
    let needle_bytes = needle.as_bytes();
    if needle_bytes.is_empty() || bytes.len() < needle_bytes.len() {
        return false;
    }
    let mut offset = 0usize;
    while let Some(pos) = haystack_lower[offset..].find(needle) {
        let start = offset + pos;
        let end = start + needle_bytes.len();
        let before_ok = start == 0
            || !haystack_lower[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric());
        let after_ok = end == bytes.len()
            || !haystack_lower[end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        offset = start + 1;
    }
    false
}

/// Extracts sorted, lowercased recording-version hint tokens matching legacy
/// `recordingVersionHint` (`live`, `现场`, `remaster(ed)`, `重制`, `acoustic`, `unplugged`,
/// `不插电`, `instrumental`, `伴奏`) joined with `":"`.
pub fn recording_version_hint(title: Option<&str>, album: Option<&str>) -> String {
    let combined = format!("{} {}", title.unwrap_or(""), album.unwrap_or("")).to_lowercase();
    let mut tokens: BTreeSet<&str> = BTreeSet::new();
    for word in [
        "live",
        "remastered",
        "remaster",
        "acoustic",
        "unplugged",
        "instrumental",
    ] {
        if contains_ascii_word(&combined, word) {
            tokens.insert(word);
        }
    }
    for cjk in ["现场", "重制", "不插电", "伴奏"] {
        if combined.contains(cjk) {
            tokens.insert(cjk);
        }
    }
    tokens.into_iter().collect::<Vec<_>>().join(":")
}

/// Computes the recording key grouping tracks by logical identity and normalized version hint.
pub fn get_recording_identity_key(
    track_id: &str,
    title: &str,
    artist: &str,
    album: Option<&str>,
) -> String {
    let logical = get_logical_track_key(track_id, title, artist);
    let hint = recording_version_hint(Some(title), album);
    if hint.is_empty() {
        logical
    } else {
        format!("{logical}::ver:{hint}")
    }
}

/// Normalizes a filesystem path into forward-slash portable form with lowercased Windows drive
/// prefix (`C:\Music\` -> `c:/Music`).
pub fn normalize_portable_library_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let replaced = trimmed.replace('\\', "/");
    let without_trailing = if replaced.len() > 1 {
        replaced.trim_end_matches('/')
    } else {
        replaced.as_str()
    };
    let bytes = without_trailing.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let mut out = String::with_capacity(without_trailing.len());
        out.push((bytes[0] as char).to_ascii_lowercase());
        out.push_str(&without_trailing[1..]);
        out
    } else {
        without_trailing.to_string()
    }
}

/// Portable form of a folder that will be opened again. [`normalize_portable_library_path`] turns
/// `E:\` into `e:`, which only works as a prefix: Windows reads it as that drive's current directory.
pub fn portable_library_root(raw: &str) -> String {
    let mut root = normalize_portable_library_path(raw);
    if is_drive_prefix(&root) {
        root.push('/');
    }
    root
}

/// Whether a normalized path is a bare drive such as `e:`.
pub fn is_drive_prefix(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic())
}

/// Reverses Unicode scalar values of a portable path for suffix B-tree matching.
pub fn reverse_playlist_path(portable_path: &str) -> String {
    portable_path.chars().rev().collect()
}

/// Computes `version_source_key` matching legacy `versionSourceKey`:
/// non-local -> JSON `["<source>","<ncmSongId_or_id>"]`,
/// local -> JSON `["local","<norm_path>",<sacd_track_or_null>,<cue_range_or_null>]`.
pub fn version_source_key(
    track_id: &str,
    source: Option<&str>,
    file_path: Option<&str>,
    ncm_song_id: Option<&str>,
    sacd_track: Option<u32>,
    cue_range: Option<(f64, f64)>,
) -> String {
    let src = source
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("local")
        .to_lowercase();
    if src != "local" {
        let ext_id = ncm_song_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| track_id.trim());
        serde_json::json!([src, ext_id]).to_string()
    } else {
        let norm = file_path
            .map(normalize_portable_library_path)
            .unwrap_or_default();
        let range_val = match cue_range {
            Some((s, e)) if s.is_finite() && e.is_finite() => {
                serde_json::json!(format!("{s:.3}-{e:.3}"))
            }
            _ => serde_json::Value::Null,
        };
        let sub_val = match sacd_track {
            Some(n) => serde_json::Value::from(n),
            None => serde_json::Value::Null,
        };
        serde_json::json!(["local", norm, sub_val, range_val]).to_string()
    }
}

/// Prefer explicit album identity, then its tagged owner, then the containing directory.
pub fn get_album_identity(
    album: &str,
    artist: &str,
    album_id: Option<&str>,
    album_artist: Option<&str>,
    dir_path: Option<&str>,
) -> String {
    if let Some(id) = album_id.map(str::trim).filter(|s| !s.is_empty()) {
        return format!("id:{id}");
    }
    let norm_album = normalize_logical_track_text(Some(album));
    let album_name = if norm_album.is_empty() {
        "未知专辑".to_string()
    } else {
        norm_album
    };
    let clean_album_artist = album_artist.map(str::trim).unwrap_or("");
    let clean_artist = artist.trim();
    if !clean_album_artist.is_empty() {
        return format!(
            "name:{}\x1f{album_name}",
            normalize_logical_track_text(Some(clean_album_artist))
        );
    }
    if let Some(dir) = dir_path.map(str::trim).filter(|s| !s.is_empty()) {
        let norm_dir = normalize_portable_library_path(dir);
        if !norm_dir.is_empty() {
            return format!("dir:{norm_dir}\x1f{album_name}");
        }
    }
    let owner = if !clean_artist.is_empty() {
        normalize_logical_track_text(Some(clean_artist))
    } else {
        "未知艺术家".to_string()
    };
    format!("name:{owner}\x1f{album_name}")
}

/// Splits an artist credit string into normalized individual artist names matching
/// `libraryArtistCredits` (`src/main/library/libraryDatabaseCollections.ts`), preserving `AC/DC`.
pub fn library_artist_credits(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut amp_parts: Vec<&str> = Vec::new();
    // Split on whitespace + (& or ＆) + whitespace
    let mut start = 0usize;
    let chars: Vec<(usize, char)> = trimmed.char_indices().collect();
    for (idx, (byte_idx, ch)) in chars.iter().enumerate() {
        if (*ch == '&' || *ch == '＆') && idx > 0 && idx + 1 < chars.len() {
            let prev_ws = chars[idx - 1].1.is_whitespace();
            let next_ws = chars[idx + 1].1.is_whitespace();
            if prev_ws && next_ws {
                amp_parts.push(trimmed[start..*byte_idx].trim());
                start = *byte_idx + ch.len_utf8();
            }
        }
    }
    amp_parts.push(trimmed[start..].trim());

    let mut credits = Vec::new();
    let mut seen = BTreeSet::new();
    for part in amp_parts {
        if part.is_empty() {
            continue;
        }
        // Preserve exact "AC/DC" (case-insensitive)
        if part.eq_ignore_ascii_case("ac/dc") {
            let key = part.to_lowercase();
            if seen.insert(key) {
                credits.push(part.to_string());
            }
            continue;
        }
        // Split on '/' or '／' while protecting internal AC/DC tokens
        let protected = protect_acdc(part);
        for sub in protected.split(['/', '／']) {
            let clean = unprotect_acdc(sub).trim().to_string();
            if clean.is_empty() {
                continue;
            }
            let dedup_key = clean.to_lowercase();
            if seen.insert(dedup_key) {
                credits.push(clean);
            }
        }
    }
    credits
}

const ACDC_SENTINEL: &str = "\x01ACDC\x01";

fn protect_acdc(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    if !lower.contains("ac/dc") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut idx = 0usize;
    while idx < input.len() {
        if idx + 5 <= input.len()
            && input.is_char_boundary(idx)
            && input.is_char_boundary(idx + 5)
            && input[idx..idx + 5].eq_ignore_ascii_case("ac/dc")
        {
            out.push_str(ACDC_SENTINEL);
            idx += 5;
        } else if let Some(ch) = input[idx..].chars().next() {
            out.push(ch);
            idx += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn unprotect_acdc(input: &str) -> String {
    input.replace(ACDC_SENTINEL, "AC/DC")
}

/// Split a single unstructured local audio tag. Provider labels use `library_artist_credits`
/// instead: their historically significant punctuation may be part of a band's name.
pub fn local_file_artist_credits(raw: &str) -> Vec<String> {
    fn separator(c: char) -> bool {
        matches!(c, ',' | '，' | ';' | '；' | '、' | '&' | '＆' | '/' | '／' | '\0')
    }
    fn protected_prefix(s: &str, name: &str) -> Option<usize> {
        let mut chars = s.char_indices().peekable();
        for wanted in name.chars() {
            if wanted == ' ' {
                while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
            } else {
                let (_, actual) = chars.next()?;
                let folded = match actual { '／' => '/', '，' => ',', '＆' => '&', c => c };
                if !folded.eq_ignore_ascii_case(&wanted) { return None; }
            }
        }
        let end = chars.peek().map_or(s.len(), |(i, _)| *i);
        let rest = s[end..].trim_start();
        (rest.is_empty() || rest.starts_with(separator)).then_some(end)
    }
    let mut rest = raw;
    let mut credits = Vec::new();
    let mut seen = BTreeSet::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || separator(c));
        if rest.is_empty() { break; }
        let end = ["AC/DC", "Earth, Wind & Fire"].iter()
            .find_map(|known| protected_prefix(rest, known))
            .unwrap_or_else(|| rest.find(separator).unwrap_or(rest.len()));
        let name = rest[..end].trim();
        if !name.is_empty() && seen.insert(name.to_lowercase()) {
            credits.push(name.to_owned());
        }
        rest = &rest[end..];
    }
    credits
}

pub(crate) fn resolved_artist_credits(source: &str, track: &Value, fallback: &str) -> Vec<Value> {
    let local = source.is_empty() || source == "local";
    // Structured provider IDs must stay attached to their names; unmatched positions are not identities.
    let structured: Vec<_> = track["artists"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["name"].as_str().is_some_and(|n| !n.trim().is_empty()))
        .collect();
    let tags = &track["identityTags"];
    let mut file = Vec::new();
    if local && tags["version"] == 1 && tags["scope"] == "audio_file" {
        if let Some(a) = tags["ncm"]["artists"].as_array() {
            file.extend(
                a.iter()
                    .filter_map(|v| v["name"].as_str())
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(|n| json!({"name":n})),
            );
        }
    }
    let embedded_ncm = !file.is_empty();
    if local && !embedded_ncm {
        let observed = track["nativeFileArtistNames"].as_array().or_else(|| {
            (tags["version"] == 1 && tags["scope"] == "audio_file" && tags["artists"]["origin"] == "audio_tag")
                .then(|| tags["artists"]["value"].as_array()).flatten()
        });
        file.extend(observed.into_iter().flatten().filter_map(Value::as_str)
            .map(str::trim).filter(|s| !s.is_empty()).map(|name| json!({"name":name})));
    }
    let mut seen = BTreeSet::new();
    file.retain(|c| seen.insert(c["name"].as_str().unwrap_or("").to_owned()));
    let explicit = structured.len() > 1 || structured.first().is_some_and(|v| {
        v["id"].is_number() || v["id"].as_str().is_some_and(|id| !id.trim().is_empty())
    });
    let single = structured.first().and_then(|v| v["name"].as_str()).map(str::trim);
    let copied_label = single == Some(fallback.trim()) ||
        (file.len() == 1 && single == file[0]["name"].as_str().map(str::trim));
    let names = if !structured.is_empty() && (!local || explicit || !copied_label)
    {
        structured.into_iter().cloned().collect()
    } else if file.len() > 1 || embedded_ncm {
        file
    } else {
        let display = file
            .first()
            .and_then(|a| a["name"].as_str())
            .unwrap_or_else(|| fallback);
        let names = if local { local_file_artist_credits(display) } else { library_artist_credits(display) };
        names
            .into_iter()
            .map(|name| json!({"name":name}))
            .collect()
    };
    let mut seen = BTreeSet::new();
    names
        .iter()
        .take(128)
        .filter_map(|a| {
            let name = a["name"].as_str()?.trim();
            if name.is_empty() || !seen.insert((name.to_lowercase(), a.get("id").map(Value::to_string))) {
                return None;
            }
            let mut credit = json!({"name":name});
            if a["id"].is_string() || a["id"].is_number() {
                credit["id"] = a["id"].clone()
            }
            Some(credit)
        })
        .collect()
}
pub const DEFAULT_GENRE_SEPARATORS: &str = ",，;；、/";

/// Matches the original settings contract: unique scalar values, no CR/LF/tab,
/// at most 32 separators, and the default when none remain.
pub fn normalize_genre_separators(value: &str) -> String {
    let mut seen = BTreeSet::new();
    let separators: String = value
        .chars()
        .filter(|ch| !matches!(ch, '\r' | '\n' | '\t') && seen.insert(*ch))
        .take(32)
        .collect();
    if separators.is_empty() {
        DEFAULT_GENRE_SEPARATORS.into()
    } else {
        separators
    }
}

/// Splits tag values using the original default separators.
pub fn split_genre_values(raw: &str) -> Vec<String> {
    split_genre_values_with_separators(raw, DEFAULT_GENRE_SEPARATORS)
}

/// Splits configured separators literally, preserving the first spelling of
/// each case-insensitively deduplicated value within a track.
pub fn split_genre_values_with_separators(raw: &str, separators: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let separators = normalize_genre_separators(separators);
    for piece in raw.split(|ch| separators.contains(ch)) {
        let trimmed = piece.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_lowercase()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Computes the deterministic CUE virtual track ID matching `src/main/library/cueLibrary.ts`:
/// `"local:cue:" + hex(sha256(norm_audio + "\0" + norm_cue + "\0" + track_number))[..24]`.
pub fn stable_cue_track_id(audio_path: &str, cue_path: &str, track_number: u32) -> String {
    let audio_norm = normalize_portable_library_path(audio_path);
    let cue_norm = normalize_portable_library_path(cue_path);
    let mut hasher = Sha256::new();
    hasher.update(audio_norm.as_bytes());
    hasher.update(b"\0");
    hasher.update(cue_norm.as_bytes());
    hasher.update(b"\0");
    hasher.update(track_number.to_string().as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(24);
    for byte in &digest[..12] {
        hex.push_str(&format!("{byte:02x}"));
    }
    format!("local:cue:{hex}")
}

/// Computes canonical recording key for a physical file / segment key.
pub fn compute_stable_hex_id(prefix: &str, input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(24);
    for byte in &digest[..12] {
        hex.push_str(&format!("{byte:02x}"));
    }
    format!("{prefix}{hex}")
}
