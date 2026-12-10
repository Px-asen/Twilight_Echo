//! AMLL TTML parser supporting `<ttm:agent>`, `itunes:key`, `ttm:role="x-bg"`,
//! `x-translation`, `x-roman`, 0.2s duet lane pairing, and Latin word-spacing
//! reconstruction.

use std::collections::HashMap;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::error::{MediaError, Result};
use crate::lyrics::{LyricLine, LyricVoiceLane, LyricVoiceLayer, LyricVoiceRole, LyricWord};

pub const DUET_ONSET_TOLERANCE_SECONDS: f64 = 0.2;

pub fn parse_ttml_time(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(rest) = trimmed.strip_suffix("ms") {
        let v = rest.trim().parse::<f64>().ok()?;
        return (v.is_finite() && v >= 0.0).then_some(v / 1000.0);
    }
    if let Some(rest) = trimmed.strip_suffix('s') {
        let v = rest.trim().parse::<f64>().ok()?;
        return (v.is_finite() && v >= 0.0).then_some(v);
    }
    if let Some(rest) = trimmed.strip_suffix('m') {
        let v = rest.trim().parse::<f64>().ok()?;
        return (v.is_finite() && v >= 0.0).then_some(v * 60.0);
    }
    if let Some(rest) = trimmed.strip_suffix('h') {
        let v = rest.trim().parse::<f64>().ok()?;
        return (v.is_finite() && v >= 0.0).then_some(v * 3600.0);
    }

    if trimmed.contains(':') {
        let parts: Vec<&str> = trimmed.split(':').collect();
        match parts.len() {
            2 => {
                let mins = parts[0].parse::<f64>().ok()?;
                let secs = parts[1].parse::<f64>().ok()?;
                return (mins.is_finite() && secs.is_finite() && mins >= 0.0 && secs >= 0.0)
                    .then_some(mins * 60.0 + secs);
            }
            3 => {
                let hrs = parts[0].parse::<f64>().ok()?;
                let mins = parts[1].parse::<f64>().ok()?;
                let secs = parts[2].parse::<f64>().ok()?;
                return (hrs.is_finite()
                    && mins.is_finite()
                    && secs.is_finite()
                    && hrs >= 0.0
                    && mins >= 0.0
                    && secs >= 0.0)
                    .then_some(hrs * 3600.0 + mins * 60.0 + secs);
            }
            _ => return None,
        }
    }

    let plain = trimmed.parse::<f64>().ok()?;
    (plain.is_finite() && plain >= 0.0).then_some(plain)
}

fn is_non_cjk_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || ('\u{00C0}'..='\u{024F}').contains(&c)
        || ('\u{0370}'..='\u{03FF}').contains(&c)
        || ('\u{0400}'..='\u{04FF}').contains(&c)
        || ('\u{1E00}'..='\u{1EFF}').contains(&c)
}

fn is_closing_or_punct(c: char) -> bool {
    matches!(
        c,
        ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '"' | '\'' | '’' | '”' | '%'
    )
}

fn is_opening_punct(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '"' | '\'' | '‘' | '“')
}

/// Decides whether a space should be inserted between two adjacent TTML word spans.
pub fn should_insert_ttml_space(left: &str, right: &str) -> bool {
    let Some(last) = left.chars().last() else {
        return false;
    };
    let Some(first) = right.chars().next() else {
        return false;
    };
    if last.is_whitespace() || first.is_whitespace() {
        return false;
    }
    if is_opening_punct(last) || is_closing_or_punct(first) {
        return false;
    }
    let left_joinable = is_non_cjk_word_char(last) || is_closing_or_punct(last);
    let right_joinable = is_non_cjk_word_char(first);
    left_joinable && right_joinable
}

fn attr_by_suffix(e: &BytesStart<'_>, name_or_suffix: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        let key = String::from_utf8_lossy(attr.key.as_ref());
        let local = key.rsplit(':').next().unwrap_or(&key);
        if key.eq_ignore_ascii_case(name_or_suffix) || local.eq_ignore_ascii_case(name_or_suffix) {
            return attr
                .normalized_value(XmlVersion::Implicit1_0)
                .ok()
                .map(|s| s.into_owned());
        }
    }
    None
}

fn local_name(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    s.rsplit(':').next().unwrap_or(&s).to_ascii_lowercase()
}

#[derive(Debug, Clone)]
enum SpanKind {
    Word {
        begin: Option<f64>,
        end: Option<f64>,
        buf: String,
    },
    Background {
        begin: Option<f64>,
        end: Option<f64>,
        words: Vec<LyricWord>,
        plain: String,
        translation: String,
        romanization: String,
    },
    Translation {
        buf: String,
    },
    Roman {
        buf: String,
    },
    Plain,
}

#[derive(Debug, Clone)]
struct ActiveParagraph {
    begin: f64,
    end: Option<f64>,
    agent: Option<String>,
    key: Option<String>,
    words: Vec<LyricWord>,
    plain: String,
    translation: String,
    romanization: String,
    backgrounds: Vec<LyricVoiceLayer>,
}

fn append_word_text(
    target_text: &mut String,
    words: &mut Vec<LyricWord>,
    text: &str,
    begin: Option<f64>,
    end: Option<f64>,
) {
    if text.is_empty() {
        return;
    }
    if text.trim().is_empty() {
        if let Some(last) = words.last_mut() {
            last.space_after = Some(true);
        }
        if !target_text.ends_with(char::is_whitespace) && !target_text.is_empty() {
            target_text.push(' ');
        }
        return;
    }

    let trimmed = text.trim();
    if let Some(prev) = words.last_mut()
        && prev.space_after != Some(true)
        && should_insert_ttml_space(&prev.text, trimmed)
    {
        prev.space_after = Some(true);
        target_text.push(' ');
    }

    target_text.push_str(trimmed);
    if let Some(t) = begin {
        words.push(LyricWord {
            time: t,
            end_time: end,
            text: trimmed.to_string(),
            space_after: None,
        });
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TtmlAgentInfo {
    pub id: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedAmllTtml {
    pub agents: Vec<TtmlAgentInfo>,
    pub lines: Vec<LyricLine>,
}

pub fn parse_amll_ttml(xml: &str) -> Result<ParsedAmllTtml> {
    let lower = xml.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<!entity") {
        return Err(MediaError::Xml(
            "TTML cannot declare custom DOCTYPE or ENTITY definitions".into(),
        ));
    }

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut agents = Vec::<TtmlAgentInfo>::new();
    let mut agent_kinds = HashMap::<String, String>::new();
    let mut in_body = false;
    let mut current_p: Option<ActiveParagraph> = None;
    let mut span_stack: Vec<SpanKind> = Vec::new();
    let mut parsed_paragraphs: Vec<ActiveParagraph> = Vec::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let tag = local_name(e.name().as_ref());
                if tag == "agent" {
                    let id = attr_by_suffix(&e, "id").unwrap_or_default();
                    let kind = attr_by_suffix(&e, "type").unwrap_or_else(|| "person".into());
                    if !id.is_empty() {
                        agent_kinds.insert(id.clone(), kind.clone());
                        agents.push(TtmlAgentInfo { id, kind });
                    }
                } else if tag == "body" {
                    in_body = true;
                } else if in_body && tag == "p" {
                    let begin = attr_by_suffix(&e, "begin")
                        .as_deref()
                        .and_then(parse_ttml_time)
                        .unwrap_or(0.0);
                    let end = attr_by_suffix(&e, "end")
                        .as_deref()
                        .and_then(parse_ttml_time);
                    let agent = attr_by_suffix(&e, "agent");
                    let key = attr_by_suffix(&e, "key");
                    current_p = Some(ActiveParagraph {
                        begin,
                        end,
                        agent,
                        key,
                        words: Vec::new(),
                        plain: String::new(),
                        translation: String::new(),
                        romanization: String::new(),
                        backgrounds: Vec::new(),
                    });
                } else if let Some(p) = &mut current_p
                    && tag == "span"
                {
                    let role = attr_by_suffix(&e, "role")
                        .map(|r| r.to_ascii_lowercase())
                        .unwrap_or_default();
                    let begin = attr_by_suffix(&e, "begin")
                        .as_deref()
                        .and_then(parse_ttml_time);
                    let end = attr_by_suffix(&e, "end")
                        .as_deref()
                        .and_then(parse_ttml_time);
                    let _ = p;
                    let kind = match role.as_str() {
                        "x-bg" => SpanKind::Background {
                            begin,
                            end,
                            words: Vec::new(),
                            plain: String::new(),
                            translation: String::new(),
                            romanization: String::new(),
                        },
                        "x-translation" => SpanKind::Translation { buf: String::new() },
                        "x-roman" => SpanKind::Roman { buf: String::new() },
                        _ if begin.is_some() => SpanKind::Word {
                            begin,
                            end,
                            buf: String::new(),
                        },
                        _ => SpanKind::Plain,
                    };
                    span_stack.push(kind);
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = local_name(e.name().as_ref());
                if tag == "agent" {
                    let id = attr_by_suffix(&e, "id").unwrap_or_default();
                    let kind = attr_by_suffix(&e, "type").unwrap_or_else(|| "person".into());
                    if !id.is_empty() {
                        agent_kinds.insert(id.clone(), kind.clone());
                        agents.push(TtmlAgentInfo { id, kind });
                    }
                }
            }
            Ok(Event::Text(e)) => {
                let Some(p) = &mut current_p else {
                    continue;
                };
                let text = e
                    .decode()
                    .map_err(|err| MediaError::Xml(err.to_string()))?
                    .into_owned();
                if let Some(top) = span_stack.last_mut() {
                    match top {
                        SpanKind::Word { buf, .. } => buf.push_str(&text),
                        SpanKind::Translation { buf } => buf.push_str(&text),
                        SpanKind::Roman { buf } => buf.push_str(&text),
                        SpanKind::Background { plain, words, .. } => {
                            append_word_text(plain, words, &text, None, None);
                        }
                        SpanKind::Plain => {
                            append_word_text(&mut p.plain, &mut p.words, &text, None, None);
                        }
                    }
                } else {
                    append_word_text(&mut p.plain, &mut p.words, &text, None, None);
                }
            }
            Ok(Event::End(e)) => {
                let tag = local_name(e.name().as_ref());
                if tag == "body" {
                    in_body = false;
                } else if tag == "span"
                    && let Some(popped) = span_stack.pop()
                    && let Some(p) = &mut current_p
                {
                    match popped {
                        SpanKind::Word { begin, end, buf } => {
                            let inside_bg = span_stack
                                .iter_mut()
                                .rev()
                                .find(|s| matches!(s, SpanKind::Background { .. }));
                            if let Some(SpanKind::Background { plain, words, .. }) = inside_bg {
                                append_word_text(plain, words, &buf, begin, end);
                            } else {
                                append_word_text(&mut p.plain, &mut p.words, &buf, begin, end);
                            }
                        }
                        SpanKind::Translation { buf } => {
                            let clean = buf.trim().to_string();
                            let inside_bg = span_stack
                                .iter_mut()
                                .rev()
                                .find(|s| matches!(s, SpanKind::Background { .. }));
                            if let Some(SpanKind::Background { translation, .. }) = inside_bg {
                                if !clean.is_empty() {
                                    *translation = clean;
                                }
                            } else if !clean.is_empty() {
                                p.translation = clean;
                            }
                        }
                        SpanKind::Roman { buf } => {
                            let clean = buf.trim().to_string();
                            let inside_bg = span_stack
                                .iter_mut()
                                .rev()
                                .find(|s| matches!(s, SpanKind::Background { .. }));
                            if let Some(SpanKind::Background { romanization, .. }) = inside_bg {
                                if !clean.is_empty() {
                                    *romanization = clean;
                                }
                            } else if !clean.is_empty() {
                                p.romanization = clean;
                            }
                        }
                        SpanKind::Background {
                            begin,
                            end,
                            words,
                            plain,
                            translation,
                            romanization,
                        } => {
                            let bg_text = plain.trim().to_string();
                            if !bg_text.is_empty() || !words.is_empty() {
                                let bg_time = begin
                                    .or_else(|| words.first().map(|w| w.time))
                                    .unwrap_or(p.begin);
                                let bg_end = end.or_else(|| words.last().and_then(|w| w.end_time));
                                let idx = p.backgrounds.len();
                                let base_key = p.key.as_deref().unwrap_or("p");
                                p.backgrounds.push(LyricVoiceLayer {
                    translation_words:vec![],romanization_words:vec![],
                                    voice_key: format!("bg:{base_key}:{idx}"),
                                    role: LyricVoiceRole::Background,
                                    lane: None,
                                    speaker: p.agent.clone(),
                                    group: p.key.clone(),
                                    time: Some(bg_time),
                                    end_time: bg_end,
                                    text: bg_text,
                                    words: (!words.is_empty()).then_some(words),
                                    translation: (!translation.is_empty()).then_some(translation),
                                    romanization: (!romanization.is_empty())
                                        .then_some(romanization),
                                });
                            }
                        }
                        SpanKind::Plain => {}
                    }
                } else if tag == "p"
                    && let Some(p) = current_p.take()
                {
                    span_stack.clear();
                    if !p.plain.trim().is_empty()
                        || !p.words.is_empty()
                        || !p.backgrounds.is_empty()
                    {
                        parsed_paragraphs.push(p);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MediaError::Xml(e.to_string())),
            _ => {}
        }
    }

    let mut speaker_order: Vec<String> = Vec::new();
    for p in &parsed_paragraphs {
        if let Some(agent_id) = &p.agent {
            let is_group = agent_kinds
                .get(agent_id)
                .is_some_and(|k| k.eq_ignore_ascii_case("group"));
            if !is_group && !speaker_order.contains(agent_id) {
                speaker_order.push(agent_id.clone());
            }
        }
    }
    let has_duet = speaker_order.len() > 1;
    let first_speaker = speaker_order.first().cloned();

    let mut duet_group_ids: Vec<Option<String>> = vec![None; parsed_paragraphs.len()];
    if has_duet {
        let mut group_counter = 0usize;
        for i in 1..parsed_paragraphs.len() {
            let prev = &parsed_paragraphs[i - 1];
            let curr = &parsed_paragraphs[i];
            if prev.agent != curr.agent
                && (curr.begin - prev.begin).abs() <= DUET_ONSET_TOLERANCE_SECONDS
            {
                let gid = duet_group_ids[i - 1].clone().unwrap_or_else(|| {
                    group_counter += 1;
                    format!("duet:{group_counter}")
                });
                duet_group_ids[i - 1] = Some(gid.clone());
                duet_group_ids[i] = Some(gid);
            }
        }
    }

    let mut lines = Vec::with_capacity(parsed_paragraphs.len());
    for (idx, p) in parsed_paragraphs.into_iter().enumerate() {
        let lane = if has_duet {
            match p.agent.as_deref() {
                Some(a) if Some(a) == first_speaker.as_deref() => Some(LyricVoiceLane::Left),
                Some(a)
                    if agent_kinds
                        .get(a)
                        .is_some_and(|k| k.eq_ignore_ascii_case("group")) =>
                {
                    None
                }
                Some(_) => Some(LyricVoiceLane::Right),
                None => None,
            }
        } else {
            None
        };

        let group = duet_group_ids[idx].clone().or_else(|| p.key.clone());
        let mut voices = Vec::new();
        let lead_text = p.plain.trim().to_string();
        let trans = (!p.translation.trim().is_empty()).then(|| p.translation.trim().to_string());
        let roman = (!p.romanization.trim().is_empty()).then(|| p.romanization.trim().to_string());

        if has_duet || !p.backgrounds.is_empty() {
            voices.push(LyricVoiceLayer {
                    translation_words:vec![],romanization_words:vec![],
                voice_key: format!("lead:{}", p.key.as_deref().unwrap_or(&idx.to_string())),
                role: LyricVoiceRole::Lead,
                lane,
                speaker: p.agent.clone(),
                group: group.clone(),
                time: Some(p.begin),
                end_time: p.end,
                text: lead_text.clone(),
                words: (!p.words.is_empty()).then_some(p.words.clone()),
                translation: trans.clone(),
                romanization: roman.clone(),
            });
            for mut bg in p.backgrounds {
                bg.lane = lane;
                bg.group = group.clone();
                voices.push(bg);
            }
        }

        lines.push(LyricLine {
            time: Some(p.begin),
            end_time: p.end,
            text: lead_text,
            translation: trans,
            romanization: roman,
            timed: true,
            words: (!p.words.is_empty()).then_some(p.words),
            row_key: p
                .key
                .or_else(|| (!voices.is_empty()).then(|| format!("ttml:{idx}"))),
            voices: (!voices.is_empty()).then_some(voices),
        });
    }

    lines.sort_by(|a, b| a.time.unwrap_or(0.0).total_cmp(&b.time.unwrap_or(0.0)));
    Ok(ParsedAmllTtml { agents, lines })
}
