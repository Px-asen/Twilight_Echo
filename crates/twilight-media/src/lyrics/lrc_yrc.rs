//! Standard LRC, Enhanced Word-LRC, NetEase YRC, JSON credit line, and `[te:voice]` parser/serializer.

use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

use crate::lyrics::{
    LyricLine, LyricVoiceLane, LyricVoiceMetadata, LyricVoiceRole, LyricWord, TimedLyricEntry,
};

static VOICE_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\[te:voice([^\]]*)\]\s*").expect("valid regex"));
static LRC_TS_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\[\d{1,3}:\d{2}(?:[.:]\d{1,3})?\])+").expect("valid regex"));
static LRC_TS_SINGLE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]").expect("valid regex"));
static INLINE_WORD_TS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?>").expect("valid regex"));
static YRC_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[(\d+),(\d+)\](.*)$").expect("valid regex"));
static YRC_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\((\d+),(\d+),\d+\)([^(]*)").expect("valid regex"));
static LRC_META_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[[a-zA-Z]{1,16}:[^\]]*\]$").expect("valid regex"));

fn parse_fraction_seconds(frac: Option<&str>) -> f64 {
    let Some(raw) = frac else {
        return 0.0;
    };
    if raw.is_empty() {
        return 0.0;
    }
    let val: f64 = raw.parse().unwrap_or(0.0);
    match raw.len() {
        1 => val / 10.0,
        2 => val / 100.0,
        _ => val / 1000.0,
    }
}

fn parse_voice_attrs(attr_str: &str) -> Option<LyricVoiceMetadata> {
    let mut role: Option<LyricVoiceRole> = None;
    let mut lane: Option<LyricVoiceLane> = None;
    let mut speaker: Option<String> = None;
    let mut group: Option<String> = None;

    for token in attr_str.split_whitespace() {
        let Some((k, v)) = token.split_once('=') else {
            continue;
        };
        let value = v.trim_matches('"').trim_matches('\'');
        match k.to_ascii_lowercase().as_str() {
            "role" => match value.to_ascii_lowercase().as_str() {
                "lead" => role = Some(LyricVoiceRole::Lead),
                "background" | "bg" => role = Some(LyricVoiceRole::Background),
                "harmony" => role = Some(LyricVoiceRole::Harmony),
                _ => {}
            },
            "lane" => match value.to_ascii_lowercase().as_str() {
                "left" => lane = Some(LyricVoiceLane::Left),
                "right" => lane = Some(LyricVoiceLane::Right),
                _ => {}
            },
            "speaker" if !value.is_empty() => speaker = Some(value.to_string()),
            "group" if !value.is_empty() => group = Some(value.to_string()),
            _ => {}
        }
    }

    Some(LyricVoiceMetadata {
        role: role.unwrap_or(LyricVoiceRole::Lead),
        lane,
        speaker,
        group,
    })
}

fn canonical_lane(raw: &str) -> bool {
    raw.split(|c: char| c.is_whitespace() || c == ']')
        .any(|a| matches!(a, "lane=start" | "lane=end" | "lane=center"))
}

pub fn parse_lyric_voice_tag(raw: &str) -> Option<LyricVoiceMetadata> {
    if let Some((rest, meta)) = super::voice_draft::extract(raw) {
        return rest.trim().is_empty().then_some(meta);
    }
    // Electron uses start/end/center; a malformed canonical marker must stay literal.
    // Older native sidecars used left/right (or no lane) and quoted attributes.
    if canonical_lane(raw) {
        return None;
    }
    let caps = VOICE_TAG_RE.captures(raw)?;
    parse_voice_attrs(&caps[1])
}

pub fn serialize_lyric_voice_tag(meta: &LyricVoiceMetadata) -> String {
    let role = match meta.role {
        LyricVoiceRole::Lead => "lead",
        LyricVoiceRole::Background => "background",
        LyricVoiceRole::Harmony => "harmony",
    };
    let mut parts = vec![format!("role={role}")];
    if let Some(lane) = meta.lane {
        let l = match lane {
            LyricVoiceLane::Left => "left",
            LyricVoiceLane::Right => "right",
        };
        parts.push(format!("lane={l}"));
    }
    if let Some(speaker) = meta.speaker.as_deref().filter(|s| !s.trim().is_empty()) {
        parts.push(format!("speaker=\"{}\"", speaker.replace('"', "")));
    }
    if let Some(group) = meta.group.as_deref().filter(|s| !s.trim().is_empty()) {
        parts.push(format!("group=\"{}\"", group.replace('"', "")));
    }
    format!("[te:voice {}]", parts.join(" "))
}

pub fn extract_lyric_voice_tag(text: &str) -> (Option<LyricVoiceMetadata>, String) {
    if let Some((without, meta)) = super::voice_draft::extract(text) {
        return (Some(meta), without);
    }
    if let Some(m) = VOICE_TAG_RE.find(text)
        && !canonical_lane(m.as_str())
        && let Some(meta) = parse_lyric_voice_tag(&text[..m.end()])
    {
        return (Some(meta), text[m.end()..].trim().to_string());
    }
    (None, text.trim().to_string())
}

pub fn rewrite_lyric_voice_draft_rows(
    rows: &[(Option<f64>, String, Option<LyricVoiceMetadata>)],
) -> Vec<String> {
    rows.iter()
        .map(|(time, text, voice)| {
            let prefix = match time {
                Some(t) => format_lrc_timestamp(*t),
                None => String::new(),
            };
            let vtag = voice
                .as_ref()
                .map(|v| format!("{} ", serialize_lyric_voice_tag(v)))
                .unwrap_or_default();
            format!("{prefix}{vtag}{text}")
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct NeteaseCreditChunk {
    tx: Option<String>,
}

#[derive(Debug, Deserialize)]
struct NeteaseJsonLine {
    t: i64,
    #[serde(default)]
    c: Vec<NeteaseCreditChunk>,
}

pub fn parse_netease_json_lyric_line(line: &str) -> Option<TimedLyricEntry> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
        return None;
    }
    let parsed: NeteaseJsonLine = serde_json::from_str(trimmed).ok()?;
    let joined: String = parsed
        .c
        .into_iter()
        .filter_map(|chunk| chunk.tx)
        .collect::<Vec<_>>()
        .join("");
    let clean = joined.trim().to_string();
    if clean.is_empty() {
        return None;
    }
    let time = if parsed.t < 0 {
        0.0
    } else {
        parsed.t as f64 / 1000.0
    };
    Some(TimedLyricEntry {
        time,
        end_time: None,
        text: clean,
        words: None,
        translation: None,
        romanization: None,
        voice: None,
    })
}

pub fn parse_yrc(raw: &str) -> Vec<TimedLyricEntry> {
    let mut entries = Vec::new();
    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(credit) = parse_netease_json_lyric_line(trimmed) {
            entries.push(credit);
            continue;
        }
        let Some(caps) = YRC_LINE_RE.captures(trimmed) else {
            continue;
        };
        let start_ms: f64 = caps[1].parse().unwrap_or(0.0);
        let dur_ms: f64 = caps[2].parse().unwrap_or(0.0);
        let (prefix_voice, body) = extract_lyric_voice_tag(&caps[3]);

        let mut words = Vec::new();
        let mut full_text = String::new();
        for wcap in YRC_WORD_RE.captures_iter(&body) {
            let w_start: f64 = wcap[1].parse().unwrap_or(start_ms);
            let w_dur: f64 = wcap[2].parse().unwrap_or(0.0);
            let w_text = wcap[3].to_string();
            full_text.push_str(&w_text);
            words.push(LyricWord {
                time: w_start / 1000.0,
                end_time: Some((w_start + w_dur) / 1000.0),
                text: w_text,
                space_after: None,
            });
        }

        let (old_voice, cleaned_text) = extract_lyric_voice_tag(&full_text);
        let voice = prefix_voice.or(old_voice);
        if cleaned_text.is_empty() && words.is_empty() {
            continue;
        }
        entries.push(TimedLyricEntry {
            time: start_ms / 1000.0,
            end_time: (dur_ms > 0.0).then_some((start_ms + dur_ms) / 1000.0),
            text: cleaned_text,
            words: (!words.is_empty()).then_some(words),
            translation: None,
            romanization: None,
            voice,
        });
    }

    entries.sort_by(|a, b| a.time.total_cmp(&b.time));
    entries
}

fn parse_enhanced_words(body: &str) -> (String, Option<Vec<LyricWord>>) {
    let mut matches: Vec<(usize, usize, f64)> = Vec::new();
    for cap in INLINE_WORD_TS_RE.captures_iter(body) {
        let Some(full) = cap.get(0) else {
            continue;
        };
        let mins: f64 = cap[1].parse().unwrap_or(0.0);
        let secs: f64 = cap[2].parse().unwrap_or(0.0);
        let frac = parse_fraction_seconds(cap.get(3).map(|m| m.as_str()));
        matches.push((full.start(), full.end(), mins * 60.0 + secs + frac));
    }
    if matches.is_empty() {
        return (body.trim().to_string(), None);
    }

    let mut words = Vec::with_capacity(matches.len());
    let mut rebuilt = String::new();
    for idx in 0..matches.len() {
        let (_, end_pos, start_t) = matches[idx];
        let next_start_pos = matches
            .get(idx + 1)
            .map(|(s, _, _)| *s)
            .unwrap_or(body.len());
        let end_t = matches.get(idx + 1).map(|(_, _, t)| *t);
        let word_text = body[end_pos..next_start_pos].to_string();
        rebuilt.push_str(&word_text);
        if !word_text.is_empty() {
            words.push(LyricWord {
                time: start_t,
                end_time: end_t,
                text: word_text,
                space_after: None,
            });
        }
    }

    (
        rebuilt.trim().to_string(),
        (!words.is_empty()).then_some(words),
    )
}

pub fn parse_timed_lrc(raw: &str) -> Vec<TimedLyricEntry> {
    let mut out = Vec::new();

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(credit) = parse_netease_json_lyric_line(trimmed) {
            out.push(credit);
            continue;
        }
        if YRC_LINE_RE.is_match(trimmed) && YRC_WORD_RE.is_match(trimmed) {
            let mut yrc_rows = parse_yrc(trimmed);
            out.append(&mut yrc_rows);
            continue;
        }

        let Some(prefix_match) = LRC_TS_PREFIX_RE.find(trimmed) else {
            continue;
        };
        let ts_prefix = &trimmed[..prefix_match.end()];
        let body_raw = &trimmed[prefix_match.end()..];

        let mut timestamps = Vec::new();
        for cap in LRC_TS_SINGLE_RE.captures_iter(ts_prefix) {
            let mins: f64 = cap[1].parse().unwrap_or(0.0);
            let secs: f64 = cap[2].parse().unwrap_or(0.0);
            if secs >= 60.0 {
                continue;
            }
            let frac = parse_fraction_seconds(cap.get(3).map(|m| m.as_str()));
            timestamps.push(mins * 60.0 + secs + frac);
        }
        if timestamps.is_empty() {
            continue;
        }

        let (voice, without_voice) = extract_lyric_voice_tag(body_raw);
        let (clean_text, words) = parse_enhanced_words(&without_voice);

        for ts in timestamps {
            out.push(TimedLyricEntry {
                time: ts,
                end_time: None,
                text: clean_text.clone(),
                words: words.clone(),
                translation: None,
                romanization: None,
                voice: voice.clone(),
            });
        }
    }

    out.sort_by(|a, b| a.time.total_cmp(&b.time));
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlainLyricLine {
    pub text: String,
    pub voice: Option<LyricVoiceMetadata>,
}

pub fn parse_plain_lyric_lines(raw: &str) -> Vec<PlainLyricLine> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if LRC_META_TAG_RE.is_match(trimmed) {
            continue;
        }
        let cleaned = LRC_TS_PREFIX_RE.replace(trimmed, "").to_string();
        let cleaned = INLINE_WORD_TS_RE.replace_all(&cleaned, "").to_string();
        let (voice, text) = extract_lyric_voice_tag(&cleaned);
        if text.is_empty() && voice.is_none() {
            continue;
        }
        out.push(PlainLyricLine { text, voice });
    }
    out
}

pub fn format_lrc_timestamp(seconds: f64) -> String {
    let clamped = if seconds.is_finite() && seconds >= 0.0 {
        seconds
    } else {
        0.0
    };
    let total_ms = (clamped * 1000.0).round() as u64;
    let mins = total_ms / 60_000;
    let secs = (total_ms / 1_000) % 60;
    let ms = total_ms % 1_000;
    format!("[{mins:02}:{secs:02}.{ms:03}]")
}

fn format_enhanced_word_timestamp(seconds: f64) -> String {
    let clamped = if seconds.is_finite() && seconds >= 0.0 {
        seconds
    } else {
        0.0
    };
    let total_ms = (clamped * 1000.0).round() as u64;
    let mins = total_ms / 60_000;
    let secs = (total_ms / 1_000) % 60;
    let ms = total_ms % 1_000;
    format!("<{mins:02}:{secs:02}.{ms:03}>")
}

pub fn serialize_lrc(lines: &[LyricLine]) -> String {
    let mut out = Vec::new();
    for line in lines {
        if let Some(voices) = &line.voices
            && !voices.is_empty()
        {
            for v in voices {
                let ts = v
                    .time
                    .or(line.time)
                    .map(format_lrc_timestamp)
                    .unwrap_or_default();
                let meta = LyricVoiceMetadata {
                    role: v.role,
                    lane: v.lane,
                    speaker: v.speaker.clone(),
                    group: v.group.clone(),
                };
                out.push(format!(
                    "{ts}{} {}",
                    serialize_lyric_voice_tag(&meta),
                    v.text
                ));
            }
            continue;
        }
        let ts = line.time.map(format_lrc_timestamp).unwrap_or_default();
        out.push(format!("{ts}{}", line.text));
    }
    out.join("\n")
}

pub fn serialize_enhanced_lrc(lines: &[LyricLine]) -> String {
    let mut out = Vec::new();
    for line in lines {
        let ts = line.time.map(format_lrc_timestamp).unwrap_or_default();
        if let Some(words) = &line.words
            && !words.is_empty()
        {
            let mut body = String::new();
            for w in words {
                body.push_str(&format_enhanced_word_timestamp(w.time));
                body.push_str(&w.text);
                if w.space_after == Some(true) && !w.text.ends_with(' ') {
                    body.push(' ');
                }
            }
            out.push(format!("{ts}{body}"));
        } else {
            out.push(format!("{ts}{}", line.text));
        }
    }
    out.join("\n")
}
