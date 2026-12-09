//! AMLL's *display rows*: a paragraph is a recording/agent source, not
//! necessarily a separate row on screen. The paragraph inspection API lives in
//! ttml.rs; playback, companions and the explicit LRC conversion use this view.
use super::{
    LyricLine, LyricVoiceLane as Lane, LyricVoiceLayer as Voice, LyricVoiceRole as Role, LyricWord,
};
use crate::error::{MediaError, Result};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use roxmltree::Node;
use std::collections::HashMap;

const AGENT_ID: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'!')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b'*');

fn attr<'a>(n: Node<'a, '_>, key: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == key).map(|a| a.value())
}
fn role(n: Node<'_, '_>) -> &'static str {
    match attr(n, "role") {
        Some(r) if r.eq_ignore_ascii_case("x-bg") => "bg",
        Some(r) if r.eq_ignore_ascii_case("x-translation") => "tr",
        Some(r) if r.eq_ignore_ascii_case("x-roman") => "rom",
        _ => "",
    }
}
fn time(value: Option<&str>, inherit: f64) -> Option<f64> {
    let Some(s) = value.map(str::trim).filter(|s| !s.is_empty()) else {
        return Some(inherit);
    };
    let digits = |v: &str| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    let decimal = |v: &str| {
        let (whole, fraction) = v.split_once('.').map_or((v, None), |(a, b)| (a, Some(b)));
        (digits(whole) && fraction.is_none_or(digits))
            .then(|| v.parse::<f64>().ok())
            .flatten()
    };
    if s.contains(':') {
        let (prefix, sec) = s.rsplit_once(':')?;
        let (hours, minutes) = prefix.rsplit_once(':').unwrap_or(("0", prefix));
        let seconds = decimal(sec)?;
        if !digits(hours)
            || !digits(minutes)
            || minutes.len() > 2
            || sec.split('.').next()?.len() != 2
        {
            return None;
        }
        let value =
            hours.parse::<f64>().ok()? * 3600. + minutes.parse::<f64>().ok()? * 60. + seconds;
        return value.is_finite().then_some(value);
    }
    for (u, f) in [
        ("ms", 0.001),
        ("s", 1.),
        ("m", 60.),
        ("h", 3600.),
        ("f", 1.),
        ("t", 1.),
    ] {
        if let Some(v) = s.strip_suffix(u) {
            return decimal(v)
                .map(|x| inherit + x * f)
                .filter(|x| x.is_finite());
        }
    }
    decimal(s).filter(|x| x.is_finite())
}
fn normalized(s: &str) -> String {
    let mut out = String::new();
    let mut ws = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !ws {
                out.push(' ')
            }
            ws = true
        } else {
            out.push(c);
            ws = false
        }
    }
    out
}
fn boundary(a: &str, b: &str) -> bool {
    a.chars()
        .next_back()
        .is_some_and(|c| c.is_ascii_alphanumeric() || ",.;:!?\u{2014})".contains(c))
        && b.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
}
fn join_parts(parts: &[String], trim: bool) -> String {
    let infer = !parts.iter().any(|s| s.contains(char::is_whitespace));
    let mut out = String::new();
    for raw in parts {
        let piece = normalized(raw);
        if infer && boundary(&out, &piece) {
            out.push(' ')
        }
        out.push_str(&piece)
    }
    if trim {
        normalized(&out).trim().to_owned()
    } else {
        out
    }
}
fn text(n: Node<'_, '_>, visible: bool) -> String {
    let parts = n
        .descendants()
        .filter(Node::is_text)
        .filter(|t| {
            !visible
                || !t
                    .ancestors()
                    .take_while(|v| *v != n)
                    .any(|v| matches!(role(v), "tr" | "rom"))
        })
        .filter_map(|t| t.text().map(str::to_owned))
        .collect::<Vec<_>>();
    join_parts(&parts, false)
}
#[derive(Default)]
struct Parts {
    text: Vec<String>,
    words: Vec<LyricWord>,
    space: bool,
}
impl Parts {
    fn push(&mut self, s: String, start: f64, end: Option<f64>) {
        if self.space
            && let Some(prev) = self.words.last()
            && !prev.text.ends_with(char::is_whitespace)
            && !s.starts_with(char::is_whitespace)
        {
            let t = prev.end_time.unwrap_or(start);
            self.words.push(LyricWord {
                time: t,
                end_time: Some(t.max(start)),
                text: " ".into(),
                space_after: None,
            });
        }
        self.space = false;
        self.text.push(s.clone());
        self.words.push(LyricWord {
            time: start,
            end_time: end,
            text: s,
            space_after: None,
        });
    }
    fn finish(mut self) -> (String, Vec<LyricWord>) {
        self.words.sort_by(|a, b| a.time.total_cmp(&b.time));
        let text = join_parts(&self.text, true);
        if self
            .words
            .iter()
            .any(|w| w.text.contains(char::is_whitespace))
        {
            return (text, self.words);
        }
        let mut v: Vec<LyricWord> = vec![];
        for w in self.words {
            if let Some(p) = v.last()
                && boundary(&p.text, &w.text)
            {
                let t = p.end_time.unwrap_or(w.time);
                v.push(LyricWord {
                    time: t,
                    end_time: Some(t.max(w.time)),
                    text: " ".into(),
                    space_after: None,
                });
            }
            v.push(w)
        }
        (text, v)
    }
}
fn span(n: Node<'_, '_>, start: f64, end: Option<f64>) -> (Option<f64>, Option<f64>) {
    (
        time(attr(n, "begin"), start),
        time(attr(n, "end"), end.unwrap_or(start)),
    )
}
fn valid(s: Option<f64>, e: Option<f64>) -> Option<f64> {
    s.filter(|s| e.is_none_or(|e| e >= *s))
}
fn collect(n: Node<'_, '_>, s: f64, e: Option<f64>, root: bool, p: &mut Parts) {
    if n.is_text() {
        p.space |= n
            .text()
            .is_some_and(|t| !t.is_empty() && t.trim().is_empty());
        return;
    }
    if !n.is_element() || !root && !role(n).is_empty() {
        return;
    }
    let (a, b) = span(n, s, e);
    let v = text(n, false);
    if n.tag_name().name() == "span" && a.is_some() && !v.trim().is_empty() {
        if let Some(t) = valid(a, b) {
            p.push(v, t, b)
        }
        return;
    }
    for c in n.children() {
        collect(c, a.unwrap_or(s), b.or(e), false, p)
    }
}
type Aux = (Option<String>, Vec<LyricWord>);
fn aux(n: Node<'_, '_>, s: f64, e: Option<f64>) -> Aux {
    let (a, b) = span(n, s, e);
    let Some(t) = valid(a, b) else {
        return Default::default();
    };
    let v = text(n, false).trim().to_string();
    if v.is_empty() {
        return Default::default();
    }
    let mut p = Parts::default();
    collect(n, t, b, true, &mut p);
    (Some(v), p.finish().1)
}
struct Para {
    index: usize,
    agent: Option<String>,
    start: f64,
    end: Option<f64>,
    parts: Parts,
    tr: Aux,
    rom: Aux,
    bgs: Vec<Voice>,
}
fn voice(
    agent: &Option<String>,
    role: Role,
    t: f64,
    e: Option<f64>,
    v: String,
    w: Vec<LyricWord>,
) -> Voice {
    Voice {
        voice_key: String::new(),
        role,
        lane: None,
        speaker: agent.clone(),
        group: None,
        time: Some(t),
        end_time: e,
        text: v,
        words: (!w.is_empty()).then_some(w),
        translation: None,
        romanization: None,
        translation_words: vec![],
        romanization_words: vec![],
    }
}
fn visit(n: Node<'_, '_>, s: f64, e: Option<f64>, p: &mut Para) {
    if n.is_text() {
        let t = n.text().unwrap_or("");
        p.parts.text.push(t.into());
        p.parts.space |= !t.is_empty() && t.trim().is_empty();
        return;
    }
    if !n.is_element() {
        return;
    }
    match role(n) {
        "tr" => {
            p.tr = aux(n, s, e);
            return;
        }
        "rom" => {
            p.rom = aux(n, s, e);
            return;
        }
        "bg" => {
            let (a, b) = span(n, s, e);
            if let Some(t) = valid(a, b) {
                let v = text(n, true).trim().to_string();
                if !v.is_empty() {
                    let mut words = Parts::default();
                    collect(n, t, b, true, &mut words);
                    let mut bg = voice(&p.agent, Role::Background, t, b, v, words.finish().1);
                    for child in n.children().filter(Node::is_element) {
                        match role(child) {
                            "tr" => (bg.translation, bg.translation_words) = aux(child, t, b),
                            "rom" => (bg.romanization, bg.romanization_words) = aux(child, t, b),
                            _ => {}
                        }
                    }
                    p.bgs.push(bg);
                }
            }
            return;
        }
        _ => {}
    }
    let (a, b) = span(n, s, e);
    if n.tag_name().name() == "span" && a.is_some() {
        let v = text(n, false);
        if !v.trim().is_empty() {
            if let Some(t) = valid(a, b) {
                p.parts.push(v, t, b)
            }
            return;
        }
    }
    for c in n.children() {
        visit(c, a.unwrap_or(s), b.or(e), p)
    }
}
fn duet(a: &Voice, b: &Voice) -> bool {
    let (x, y) = (a.time.unwrap_or(0.), b.time.unwrap_or(0.));
    a.role == Role::Lead
        && b.role == Role::Lead
        && a.speaker.is_some()
        && b.speaker.is_some()
        && a.speaker != b.speaker
        && (x - y).abs() <= super::DUET_ONSET_TOLERANCE_SECONDS
        && x < b.end_time.unwrap_or(f64::INFINITY)
        && y < a.end_time.unwrap_or(f64::INFINITY)
}
pub fn parse_amll_playback_rows(xml: &str) -> Result<Vec<LyricLine>> {
    let lower = xml.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<!entity") {
        return Err(MediaError::Xml(
            "TTML cannot declare custom entities".into(),
        ));
    }
    let doc = roxmltree::Document::parse(xml.trim_start_matches('\u{feff}'))
        .map_err(|e| MediaError::Xml(e.to_string()))?;
    if !doc
        .root_element()
        .tag_name()
        .name()
        .eq_ignore_ascii_case("tt")
    {
        return Ok(vec![]);
    }
    let mut head = HashMap::<String, [Option<String>; 2]>::new();
    if let Some(n) = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "head")
    {
        for t in n.descendants().filter(Node::is_element) {
            let key = attr(t, "key").or_else(|| attr(t, "id"));
            let kind =
                format!("{} {}", t.tag_name().name(), attr(t, "role").unwrap_or("")).to_lowercase();
            if let Some(k) = key
                && ["translat", "roman", "translit"]
                    .iter()
                    .any(|s| kind.contains(s))
            {
                let v = text(t, false).trim().to_string();
                if !v.is_empty() {
                    head.entry(k.into()).or_default()
                        [usize::from(kind.contains("roman") || kind.contains("translit"))] = Some(v)
                }
            }
        }
    }
    let mut voices = vec![];
    let mut agents = Vec::<String>::new();
    for (i, node) in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
        .enumerate()
    {
        let Some(start) = time(attr(node, "begin"), 0.) else {
            continue;
        };
        let end = time(attr(node, "end"), start);
        if valid(Some(start), end).is_none() {
            continue;
        }
        let mut p = Para {
            index: i,
            agent: attr(node, "agent").map(str::to_owned),
            start,
            end,
            parts: Default::default(),
            tr: Default::default(),
            rom: Default::default(),
            bgs: vec![],
        };
        for c in node.children() {
            visit(c, start, end, &mut p)
        }
        let (v, w) = p.parts.finish();
        if !v.is_empty() {
            let mut main = voice(&p.agent, Role::Lead, p.start, p.end, v, w);
            let fallback = attr(node, "key").and_then(|k| head.get(k));
            main.translation = p.tr.0.or_else(|| fallback?.first()?.clone());
            main.romanization = p.rom.0.or_else(|| fallback?.get(1)?.clone());
            main.translation_words = p.tr.1;
            main.romanization_words = p.rom.1;
            if let Some(a) = &main.speaker
                && !agents.contains(a)
            {
                agents.push(a.clone())
            }
            voices.push((p.index, main));
        }
        voices.extend(p.bgs.into_iter().map(|v| (p.index, v)));
    }
    let mut rows: Vec<(f64, Vec<(usize, Voice)>)> = vec![];
    // Preserve the first matching source row, including unordered paragraphs,
    // without revisiting every earlier verse for each voice.
    let mut source_rows = HashMap::new();
    let mut leads: HashMap<i64, Vec<(usize, usize)>> = HashMap::new();
    for (group, v) in voices {
        let start = v.time.unwrap_or(0.);
        let second = start.floor() as i64;
        let row = if v.role == Role::Background {
            source_rows.get(&group).copied()
        } else if v.speaker.is_some() {
            (second.saturating_sub(1)..=second.saturating_add(1))
                .filter_map(|s| leads.get(&s))
                .flatten()
                .filter(|&&(row, voice)| duet(&rows[row].1[voice].1, &v))
                .map(|&(row, _)| row)
                .min()
        } else {
            None
        }
        .unwrap_or_else(|| {
            rows.push((start, Vec::new()));
            rows.len() - 1
        });
        source_rows.entry(group).or_insert(row);
        let (t, bucket) = &mut rows[row];
        if v.role == Role::Lead && v.speaker.is_some() {
            leads.entry(second).or_default().push((row, bucket.len()));
        }
        *t = t.min(start);
        bucket.push((group, v));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = vec![];
    for (i, (start, raw)) in rows.into_iter().enumerate() {
        let mut layers = vec![];
        for (j, (_, mut v)) in raw.into_iter().enumerate() {
            v.lane = if agents.len() > 1 {
                v.speaker
                    .as_ref()
                    .and_then(|s| agents.iter().position(|a| a == s))
                    .map(|n| if n % 2 == 0 { Lane::Left } else { Lane::Right })
            } else {
                None
            };
            let k = if v.role == Role::Lead {
                "lead"
            } else {
                "background"
            };
            let agent = v.speaker.as_deref().unwrap_or("default");

            let encoded = utf8_percent_encode(agent, AGENT_ID);
            v.voice_key = format!(
                "amll:{}:{encoded}:{k}:{}",
                i * 10 + j,
                (v.time.unwrap_or(start) * 1000.).round() as i64
            );
            layers.push(v);
        }
        out.push(LyricLine {
            time: Some(start),
            end_time: None,
            text: layers
                .iter()
                .map(|v| v.text.as_str())
                .collect::<Vec<_>>()
                .join(" · "),
            translation: None,
            romanization: None,
            timed: true,
            words: if layers.len() == 1 {
                layers[0].words.clone()
            } else {
                None
            },
            row_key: Some(format!("amll:{i}:{}", (start * 1000.).round() as i64)),
            voices: Some(layers),
        })
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_spacing_keeps_split_syllables_and_non_overlapping_agents_distinct() {
        let xml = r#"<tt><body><p agent="A" begin="0" end="0.1"><span begin="0" end="0.05">Sil</span><span begin="0.05" end="0.09">ver </span><span begin="0.09" end="0.1">🌙</span></p><p agent="B" begin="0.11" end="4">Moon</p></body></tt>"#;
        let rows = parse_amll_playback_rows(xml).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].text, "Silver 🌙");
        assert_eq!(rows[1].text, "Moon");
    }
    #[test]
    fn decimal_and_clock_times_do_not_admit_non_ttml_numbers() {
        assert_eq!(time(Some("2:07.500"), 4.), Some(127.5));
        assert_eq!(time(Some("2.5s"), 4.), Some(6.5));
        for bad in ["1e2", "+3s", "1:2", "0:3.", "1.2.3s"] {
            assert_eq!(time(Some(bad), 1.), None);
        }
    }
    #[test]
    fn simultaneous_agents_and_auxiliary_timings_stay_with_one_playback_row() {
        let xml = r#"<tt xmlns:ttm="urn:roles"><head><translation key="one">译文</translation></head><body><p key="one" begin="1" end="5" ttm:agent="A"><span begin="0s" end="2s">Night</span><span ttm:role="x-bg" begin="2s" end="3s"><span begin="3" end="4">echo</span><span ttm:role="x-roman" begin="3" end="4">e-ko</span></span></p><p begin="1.15" end="4" ttm:agent="B">Rain</p><p begin="5" end="8" ttm:agent="A">After</p></body></tt>"#;
        let l = parse_amll_playback_rows(xml).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].text, "Night · echo · Rain");
        let v = l[0].voices.as_ref().unwrap();
        assert_eq!(v[0].translation.as_deref(), Some("译文"));
        assert_eq!(v[0].words.as_ref().unwrap()[0].time, 1.);
        assert_eq!(v[1].time, Some(3.));
        assert_eq!(v[1].romanization_words[0].time, 3.);
        assert_eq!(v[0].lane, Some(Lane::Left));
        assert_eq!(v[2].lane, Some(Lane::Right));
        assert_eq!(l[1].time, Some(5.));
    }
}
