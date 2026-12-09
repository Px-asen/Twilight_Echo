use super::*;
use lyrics::{
    LyricVoiceLane as Lane, LyricVoiceMetadata as Meta, LyricVoiceRole as Role,
    voice_draft::{self, Row},
};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug)]
pub(super) enum Voice {
    Pick(usize),
    Lane(Option<Lane>),
    Role(Role),
    Speaker(String),
    Apply,
    Group,
    Ungroup,
    Undo,
}
pub(super) struct Arranger {
    pub rows: Arc<Vec<Row>>,
    pub selected: BTreeSet<usize>,
    pub lane: Option<Lane>,
    pub role: Role,
    pub speaker: String,
    pub speakers: Vec<String>,
    pub undo: Option<(Option<String>, Source, Sel)>,
}
impl Default for Arranger {
    fn default() -> Self {
        Self {
            rows: Arc::new(vec![]),
            selected: Default::default(),
            lane: None,
            role: Role::Lead,
            speaker: String::new(),
            speakers: vec![],
            undo: None,
        }
    }
}
impl Arranger {
    pub fn reset(&mut self, s: &str, track: bool) {
        if track {
            *self = Self::default();
        }
        self.rows = Arc::new(voice_draft::rows(s));
        self.speakers = self
            .rows
            .iter()
            .filter_map(|r| r.meta.as_ref()?.speaker.clone())
            .collect();
        self.speakers.sort();
        self.speakers.dedup();
        self.selected
            .retain(|i| self.rows.get(*i).is_some_and(|r| !r.text.is_empty()));
        self.undo = None;
    }
}
impl Deck {
    pub(super) fn voice_command(&mut self, c: Voice) {
        let v = &mut self.voice;
        let e = &mut self.draft.value;
        match c {
            Voice::Lane(l) => {
                v.lane = l;
                return;
            }
            Voice::Role(r) => {
                v.role = r;
                return;
            }
            Voice::Speaker(s) => {
                v.speaker = s;
                return;
            }
            _ => {}
        }
        if is_ttml(e.original.as_deref()) {
            return;
        }
        match c {
            Voice::Pick(i) => {
                if v.rows.get(i).is_some_and(|r| !r.text.is_empty()) && !v.selected.remove(&i) {
                    v.selected.insert(i);
                }
                return;
            }
            Voice::Undo => {
                if let Some((orig, src, s)) = v.undo.take() {
                    e.original = orig;
                    e.source = src;
                    assign(e, 0, s);
                    v.reset(e.original.as_deref().unwrap_or(""), false);
                    self.notice = "已撤销上一次编排".into();
                }
                return;
            }
            Voice::Apply | Voice::Group | Voice::Ungroup => {}
            _ => return,
        }
        let rows: Vec<_> = v.selected.iter().filter_map(|i| v.rows.get(*i)).collect();
        if rows.is_empty() {
            return;
        }
        let group = matches!(c, Voice::Group).then(|| voice_draft::group(&rows));
        let mut updates = BTreeMap::new();
        for r in rows {
            let custom = Meta {
                role: v.role,
                lane: v.lane,
                speaker: Some(v.speaker.trim().into()).filter(|s: &String| !s.is_empty()),
                group: r.meta.as_ref().and_then(|m| m.group.clone()),
            };
            let meta = match c {
                Voice::Group => Meta {
                    group: group.clone(),
                    ..r.meta.clone().unwrap_or(custom)
                },
                Voice::Ungroup => {
                    let Some(mut m) = r.meta.clone() else {
                        continue;
                    };
                    if m.group.take().is_none() {
                        continue;
                    }
                    m
                }
                _ => custom,
            };
            updates.insert(r.index, meta);
        }
        let raw = e.original.as_deref().unwrap_or("");
        let next = voice_draft::rewrite(raw, &updates);
        if next == raw {
            self.notice = "所选行无需更改".into();
            return;
        }
        let undo = (e.original.take(), e.source, selection(e, 0));
        v.reset(&next, false);
        v.undo = Some(undo);
        e.original = Some(next);
        e.source = Source::Manual;
        assign(e, 0, Sel::Manual);
        self.notice = match c {
            Voice::Group => format!("已编为同一唱段 · {}", group.unwrap_or_default()),
            Voice::Ungroup => format!("已解除 {} 行的唱段关联", updates.len()),
            _ => format!("已编排 {} 行歌词", updates.len()),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn singer_choices_follow_the_current_draft() {
        let mut a = Arranger::default();
        a.reset("[00:01][te:voice role=lead lane=start speaker=Rain]a\n[00:03][te:voice role=harmony lane=end speaker=Echo%20B]b\n[00:04][te:voice role=lead lane=end speaker=Rain]c",true);
        assert_eq!(a.speakers, ["Echo B", "Rain"]);
        a.reset("[00:01]another track", true);
        assert!(a.speakers.is_empty());
    }
}
