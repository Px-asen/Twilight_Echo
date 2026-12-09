//! Embedded bilingual lyric layer splitting and 1,500 ms nearest-timestamp
//! translation/romanization alignment (`lyricLineBuilder.ts` + `embeddedLyricLayers.ts`).

use std::collections::BTreeMap;

use crate::lyrics::lrc_yrc::{
    parse_netease_json_lyric_line, parse_plain_lyric_lines, parse_timed_lrc, parse_yrc,
};
use crate::lyrics::qrc::parse_qrc_lyrics;
use crate::lyrics::{
    LyricLine, LyricVoiceLayer, LyricVoiceMetadata, LyricVoiceRole, TimedLyricEntry,
};

pub const LAYER_MATCH_TOLERANCE_MS: f64 = 1500.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptClass {
    KanaOrHanJapanese,
    Han,
    Hangul,
    LatinOrOther,
}

fn classify_script(text: &str) -> ScriptClass {
    let mut has_kana = false;
    let mut has_han = false;
    let mut has_hangul = false;
    for ch in text.chars() {
        let code = ch as u32;
        if (0x3040..=0x30FF).contains(&code) {
            has_kana = true;
        } else if (0xAC00..=0xD7AF).contains(&code) || (0x1100..=0x11FF).contains(&code) {
            has_hangul = true;
        } else if (0x4E00..=0x9FFF).contains(&code) || (0x3400..=0x4DBF).contains(&code) {
            has_han = true;
        }
    }
    if has_kana {
        ScriptClass::KanaOrHanJapanese
    } else if has_hangul {
        ScriptClass::Hangul
    } else if has_han {
        ScriptClass::Han
    } else {
        ScriptClass::LatinOrOther
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SplitEmbeddedLyricLayers {
    pub original: Vec<TimedLyricEntry>,
    pub translation: Vec<TimedLyricEntry>,
    pub romanization: Vec<TimedLyricEntry>,
}

/// Splits embedded bilingual LRC entries where consecutive lines at identical or
/// closely stacked timestamps alternate between foreign script and Han translation.
pub fn split_embedded_lyric_layers(entries: &[TimedLyricEntry]) -> SplitEmbeddedLyricLayers {
    let mut by_ms: BTreeMap<i64, Vec<&TimedLyricEntry>> = BTreeMap::new();
    for entry in entries {
        let ms = (entry.time * 1000.0).round() as i64;
        by_ms.entry(ms).or_default().push(entry);
    }

    let bilingual_bucket_count = by_ms
        .values()
        .filter(|bucket| {
            bucket.len() == 2
                && classify_script(&bucket[0].text) != classify_script(&bucket[1].text)
        })
        .count();

    if bilingual_bucket_count < 2 {
        return SplitEmbeddedLyricLayers {
            original: entries.to_vec(),
            translation: Vec::new(),
            romanization: Vec::new(),
        };
    }

    let mut original = Vec::new();
    let mut translation = Vec::new();
    let romanization = Vec::new();

    for bucket in by_ms.values() {
        if bucket.len() == 2 && classify_script(&bucket[0].text) != classify_script(&bucket[1].text)
        {
            original.push(bucket[0].clone());
            translation.push(bucket[1].clone());
        } else {
            for item in bucket {
                original.push((*item).clone());
            }
        }
    }

    SplitEmbeddedLyricLayers {
        original,
        translation,
        romanization,
    }
}

/// Matches companion timed translation/romanization lines to original lines using
/// order-preserving nearest timestamp alignment within `LAYER_MATCH_TOLERANCE_MS` (1500 ms).
pub fn match_timed_layer(
    original: &[TimedLyricEntry],
    layer: &[TimedLyricEntry],
) -> Vec<Option<String>> {
    let mut result = vec![None; original.len()];
    if original.is_empty() || layer.is_empty() {
        return result;
    }

    let mut layer_cursor = 0usize;
    for (orig_idx, orig) in original.iter().enumerate() {
        let orig_ms = orig.time * 1000.0;
        let next_orig_ms = original
            .get(orig_idx + 1)
            .map(|n| n.time * 1000.0)
            .unwrap_or(f64::INFINITY);

        while layer_cursor < layer.len()
            && (layer[layer_cursor].time * 1000.0) < orig_ms - LAYER_MATCH_TOLERANCE_MS
        {
            layer_cursor += 1;
        }

        let mut best_idx: Option<usize> = None;
        let mut best_diff = f64::INFINITY;
        let mut scan = layer_cursor;
        while scan < layer.len() {
            let lms = layer[scan].time * 1000.0;
            if lms > orig_ms + LAYER_MATCH_TOLERANCE_MS {
                break;
            }
            let diff = (lms - orig_ms).abs();
            // Do not steal a line that clearly belongs closer to the next original line.
            let next_diff = (next_orig_ms - lms).abs();
            if diff <= next_diff && diff < best_diff {
                best_diff = diff;
                best_idx = Some(scan);
            }
            scan += 1;
        }

        if let Some(matched) = best_idx {
            let clean = layer[matched].text.trim();
            if !clean.is_empty() {
                result[orig_idx] = Some(clean.to_string());
            }
            layer_cursor = matched + 1;
        }
    }

    result
}

fn parse_any_timed_format(raw: &str) -> Vec<TimedLyricEntry> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('<')
        && trimmed.to_ascii_lowercase().contains("<qrcinfos")
        && let Ok(qrc) = parse_qrc_lyrics(trimmed)
        && !qrc.is_empty()
    {
        return qrc;
    }
    let lrc_or_yrc = parse_timed_lrc(trimmed);
    if !lrc_or_yrc.is_empty() {
        return lrc_or_yrc;
    }
    let yrc = parse_yrc(trimmed);
    if !yrc.is_empty() {
        return yrc;
    }
    trimmed
        .lines()
        .filter_map(parse_netease_json_lyric_line)
        .collect()
}

fn voice_key(meta: &LyricVoiceMetadata, index: usize, time: Option<f64>) -> String {
    let time_part = time
        .map(|t| format!("{:.3}", t))
        .unwrap_or_else(|| "plain".into());
    let role = match meta.role {
        LyricVoiceRole::Lead => "lead",
        LyricVoiceRole::Background => "bg",
        LyricVoiceRole::Harmony => "harmony",
    };
    let speaker = meta.speaker.as_deref().unwrap_or("");
    format!("voice:{index}:{time_part}:{role}:{speaker}")
}

pub fn build_lyric_lines(
    lyrics: Option<&str>,
    translated_lyrics: Option<&str>,
    romanized_lyrics: Option<&str>,
) -> Vec<LyricLine> {
    if let Some(raw_orig) = lyrics
        && raw_orig.trim_start().starts_with('<')
        && (raw_orig.contains("<tt") || raw_orig.contains("<TT"))
    {
        let mut lines = crate::lyrics::parse_amll_playback_rows(raw_orig).unwrap_or_default();
        if let Some(tr_raw) = translated_lyrics {
            let tr_entries = parse_any_timed_format(tr_raw);
            if !tr_entries.is_empty() {
                let pseudo_orig: Vec<TimedLyricEntry> = lines
                    .iter()
                    .map(|l| TimedLyricEntry {
                        time: l.time.unwrap_or(0.0),
                        end_time: l.end_time,
                        text: l.text.clone(),
                        words: None,
                        translation: None,
                        romanization: None,
                        voice: None,
                    })
                    .collect();
                for (i, tr) in match_timed_layer(&pseudo_orig, &tr_entries)
                    .into_iter()
                    .enumerate()
                {
                    if lines[i].translation.is_none() {
                        lines[i].translation = tr;
                    }
                }
            }
        }
        return lines;
    }

    let raw_orig = lyrics.unwrap_or("");
    let raw_trans = translated_lyrics.unwrap_or("");
    let raw_roman = romanized_lyrics.unwrap_or("");

    let orig_timed = parse_any_timed_format(raw_orig);
    let trans_timed = parse_any_timed_format(raw_trans);
    let roman_timed = parse_any_timed_format(raw_roman);

    if !orig_timed.is_empty() {
        let split = split_embedded_lyric_layers(&orig_timed);
        let source = if split.original.is_empty() {
            orig_timed
        } else {
            split.original
        };
        let effective_trans = if !trans_timed.is_empty() {
            trans_timed
        } else {
            split.translation
        };
        let effective_roman = if !roman_timed.is_empty() {
            roman_timed
        } else {
            split.romanization
        };

        let matched_trans = match_timed_layer(&source, &effective_trans);
        let matched_roman = match_timed_layer(&source, &effective_roman);

        return source
            .into_iter()
            .enumerate()
            .map(|(idx, entry)| {
                let translation = entry.translation.or_else(|| matched_trans[idx].clone());
                let romanization = entry.romanization.or_else(|| matched_roman[idx].clone());
                let voices = entry.voice.as_ref().map(|meta| {
                    vec![LyricVoiceLayer {
                    translation_words:vec![],romanization_words:vec![],
                        voice_key: voice_key(meta, idx, Some(entry.time)),
                        role: meta.role,
                        lane: meta.lane,
                        speaker: meta.speaker.clone(),
                        group: meta.group.clone(),
                        time: Some(entry.time),
                        end_time: entry.end_time,
                        text: entry.text.clone(),
                        words: entry.words.clone(),
                        translation: translation.clone(),
                        romanization: romanization.clone(),
                    }]
                });
                let row_key = entry
                    .voice
                    .as_ref()
                    .map(|_| format!("voice:{idx}:{:.3}", entry.time));
                LyricLine {
                    time: Some(entry.time),
                    end_time: entry.end_time,
                    text: entry.text,
                    translation,
                    romanization,
                    timed: true,
                    words: entry.words,
                    row_key,
                    voices,
                }
            })
            .collect();
    }

    if !trans_timed.is_empty() {
        return trans_timed
            .into_iter()
            .map(|entry| LyricLine {
                time: Some(entry.time),
                end_time: entry.end_time,
                text: entry.text,
                translation: None,
                romanization: None,
                timed: true,
                words: entry.words,
                row_key: None,
                voices: None,
            })
            .collect();
    }

    let plain_orig = parse_plain_lyric_lines(raw_orig);
    let plain_trans = parse_plain_lyric_lines(raw_trans);
    let plain_roman = parse_plain_lyric_lines(raw_roman);

    let has_orig = !plain_orig.is_empty();
    let count = if has_orig {
        plain_orig.len()
    } else {
        plain_trans.len()
    };

    (0..count)
        .map(|idx| {
            let text = if has_orig {
                plain_orig[idx].text.clone()
            } else {
                plain_trans[idx].text.clone()
            };
            let voice_meta = if has_orig {
                plain_orig[idx].voice.as_ref()
            } else {
                None
            };
            let translation = if has_orig {
                plain_trans.get(idx).map(|l| l.text.clone())
            } else {
                None
            };
            let romanization = plain_roman.get(idx).map(|l| l.text.clone());
            let voices = voice_meta.map(|meta| {
                vec![LyricVoiceLayer {
                    translation_words:vec![],romanization_words:vec![],
                    voice_key: voice_key(meta, idx, None),
                    role: meta.role,
                    lane: meta.lane,
                    speaker: meta.speaker.clone(),
                    group: meta.group.clone(),
                    time: None,
                    end_time: None,
                    text: text.clone(),
                    words: None,
                    translation: translation.clone(),
                    romanization: romanization.clone(),
                }]
            });
            LyricLine {
                time: None,
                end_time: None,
                text,
                translation,
                romanization,
                timed: false,
                words: None,
                row_key: voice_meta.map(|_| format!("voice:{idx}:plain")),
                voices,
            }
        })
        .collect()
}
