//! Electron-compatible voice markers. Updating a row splices only its marker;
//! word timestamps, repeated LRC onsets, metadata, whitespace and CRLF survive.
use super::{LyricVoiceLane as Lane, LyricVoiceMetadata as Meta, LyricVoiceRole as Role};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use regex::Regex;
use std::{collections::BTreeMap, sync::LazyLock};
const ESC: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[te:voice\s+([^\]]+)\]").unwrap());
static VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[A-Za-z0-9._~-]|%[0-9A-Fa-f]{2})+$").unwrap());
static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:\[\d{1,3}:\d{2}(?:[.:]\d{2,3})?\])+|\[\d+,\d+\])").unwrap()
});
static TIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\d{1,3}:\d{2}(?:[.:]\d{2,3})?\]|^\[\d+,\d+\]").unwrap());
static WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<\d{1,3}:\d{2}(?:[.:]\d{2,3})?>|\(\d+,\d+,\d+\)").unwrap());
fn value(s: &str) -> Option<String> {
    if !VALUE.is_match(s) {
        return None;
    }
    let v = percent_decode_str(s).decode_utf8().ok()?;
    (v.encode_utf16().count() <= 96 && !v.chars().any(|c| c < ' ' || c == '\u{7f}'))
        .then(|| v.into_owned())
}
fn parse(attrs: &str) -> Option<Meta> {
    let mut m = BTreeMap::new();
    for a in attrs.split_whitespace() {
        let (k, v) = a.split_once('=')?;
        if !matches!(k, "role" | "lane" | "speaker" | "group") || m.insert(k, v).is_some() {
            return None;
        }
    }
    let role = match *m.get("role")? {
        "lead" => Role::Lead,
        "background" => Role::Background,
        "harmony" => Role::Harmony,
        _ => return None,
    };
    let lane = match *m.get("lane")? {
        "center" => None,
        "start" => Some(Lane::Left),
        "end" => Some(Lane::Right),
        _ => return None,
    };
    let speaker = match m.get("speaker") {
        Some(v) => Some(value(v)?),
        None => None,
    };
    let group = match m.get("group") {
        Some(v) => Some(value(v)?),
        None => None,
    };
    Some(Meta {
        role,
        lane,
        speaker,
        group,
    })
}
pub fn role(r: Role) -> &'static str {
    match r {
        Role::Lead => "lead",
        Role::Background => "background",
        Role::Harmony => "harmony",
    }
}
pub fn lane(l: Option<Lane>) -> &'static str {
    match l {
        None => "center",
        Some(Lane::Left) => "start",
        Some(Lane::Right) => "end",
    }
}
pub fn marker(m: &Meta) -> String {
    let mut s = format!("[te:voice role={} lane={}", role(m.role), lane(m.lane));
    for (k, v) in [("speaker", &m.speaker), ("group", &m.group)] {
        if let Some(v) = v.as_ref().filter(|s| !s.is_empty()) {
            s.push_str(&format!(" {k}={}", utf8_percent_encode(v, ESC)));
        }
    }
    s.push(']');
    s
}
pub(super) fn extract(s: &str) -> Option<(String, Meta)> {
    let mut matches = TAG
        .captures_iter(s)
        .filter_map(|c| Some((c.get(0)?.range(), parse(c.get(1)?.as_str())?)));
    let (r, m) = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let mut text = s.to_owned();
    text.replace_range(r, "");
    Some((text, m))
}
#[derive(Clone, Debug)]
pub struct Row {
    pub index: usize,
    pub time: String,
    pub text: String,
    pub meta: Option<Meta>,
}
pub fn rows(s: &str) -> Vec<Row> {
    s.split('\n')
        .enumerate()
        .map(|(i, raw)| {
            let (text, meta) =
                extract(raw).map_or_else(|| (raw.to_owned(), None), |(s, m)| (s, Some(m)));
            let time = TIME.find(&text).map_or("--:--", |m| m.as_str()).to_owned();
            let text = TIME.replace_all(&text, "");
            let text = WORD.replace_all(&text, "").trim().to_owned();
            Row {
                index: i,
                text,
                time,
                meta,
            }
        })
        .collect()
}
pub fn rewrite(s: &str, updates: &BTreeMap<usize, Meta>) -> String {
    s.split('\n')
        .enumerate()
        .map(|(i, line)| {
            let Some(m) = updates.get(&i) else {
                return line.to_owned();
            };
            let mut raw = extract(line).map_or_else(|| line.to_owned(), |r| r.0);
            let pos = PREFIX.find(&raw).map_or(0, |p| p.end());
            raw.insert_str(pos, &marker(m));
            raw
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn group(rows: &[&Row]) -> String {
    if let Some(g) = rows.first().and_then(|r| r.meta.as_ref()?.group.as_ref())
        && rows
            .iter()
            .all(|r| r.meta.as_ref().and_then(|m| m.group.as_ref()) == Some(g))
    {
        return g.clone();
    }
    let id = rows
        .iter()
        .map(|r| format!("{}:{}", r.index, r.text))
        .collect::<Vec<_>>()
        .join("\n");
    let h = id.encode_utf16().fold(0x811c9dc5_u32, |h, c| {
        (h ^ u32::from(c)).wrapping_mul(0x01000193)
    });
    format!("verse-{h:08x}")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_preserve_source_timing_and_interoperate_with_playback() {
        let s = "[ar:Echo]\r\n[00:02.04][00:08.01]<00:02.04>夜 \r\n[1000,1000](1000,400,0)Night (1400,600,0)rain\r\n";
        let r = rows(s);
        assert_eq!(r[2].text, "Night rain");
        let m = Meta {
            role: Role::Harmony,
            lane: Some(Lane::Right),
            speaker: Some("夜 B".into()),
            group: Some(group(&[&r[1], &r[2]])),
        };
        let out = rewrite(s, &BTreeMap::from([(1, m.clone()), (2, m.clone())]));
        assert!(
            out.contains(
                "[00:02.04][00:08.01][te:voice role=harmony lane=end speaker=%E5%A4%9C%20B"
            )
        );
        assert!(out.contains("]<00:02.04>夜 \r\n"));
        assert!(out.ends_with("](1000,400,0)Night (1400,600,0)rain\r\n"));
        assert_eq!(rows(&out)[1].meta, Some(m.clone()));
        let y = super::super::parse_yrc(&out);
        assert_eq!(y[0].voice.as_ref(), Some(&m));
        assert_eq!(y[0].words.as_ref().unwrap().len(), 2);
    }
    #[test]
    fn invalid_or_ambiguous_tags_stay_literal() {
        for s in [
            "[te:voice role=other lane=start]",
            "[te:voice role=lead lane=center speaker=%FF]",
            "[te:voice role=lead lane=center lane=end]",
            "[te:voice role=lead lane=center][te:voice role=lead lane=start]",
        ] {
            assert!(extract(s).is_none());
            assert!(super::super::extract_lyric_voice_tag(s).0.is_none());
        }
    }
}
