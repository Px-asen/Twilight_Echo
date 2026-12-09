//! Source Rhine reader timeline and follow semantics; its render rows may overlap.
use crate::playing_music::{LyricLineModel, LyricTimelineEntry, build_lyric_timeline};
use twilight_core::PlaybackTransportState;

#[derive(Default)]
pub(super) struct ReaderTimeline {
    entries: Vec<LyricTimelineEntry>,
    pub translations: bool,
    words: bool,
    times: Vec<(f64, usize)>,
}
impl ReaderTimeline {
    pub(super) fn replace(&mut self, lines: &[LyricLineModel]) {
        self.translations = lines.iter().any(|line| {
            line.translation.as_ref().is_some_and(|t| !t.is_empty())
                || line
                    .voices
                    .iter()
                    .any(|v| v.translation.as_ref().is_some_and(|t| !t.is_empty()))
        });
        self.words = lines
            .iter()
            .any(|line| !line.words.is_empty() || line.voices.iter().any(|v| !v.words.is_empty()));
        self.entries = build_lyric_timeline(lines);
        self.times = self
            .entries
            .iter()
            .filter(|e| e.timed)
            .filter_map(|e| e.time.map(|t| (t, e.index)))
            .collect();
        self.times.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    pub(super) fn format(&self) -> &'static str {
        if self.words {
            "WORD SYNC"
        } else if self.timed() {
            "LINE SYNC"
        } else {
            "TEXT ARCHIVE"
        }
    }
    pub(super) fn timed(&self) -> bool {
        !self.times.is_empty()
    }
    pub(super) fn anchor(&self, position: f64) -> Option<usize> {
        let upper = self.times.partition_point(|(time, _)| *time <= position);
        self.times
            .get(upper.saturating_sub(1))
            .map(|(_, index)| *index)
    }
    pub(super) fn hot(&self, index: usize, position: f64, text: &str) -> bool {
        !text.is_empty()
            && self.entries.get(index).is_some_and(|e| {
                e.timed
                    && e.time
                        .zip(e.end_time)
                        .is_some_and(|(start, end)| start <= position && end > position)
            })
    }
    pub(super) fn status(
        &self,
        lines: &[LyricLineModel],
        position: f64,
        state: PlaybackTransportState,
    ) -> &'static str {
        if !self.timed() {
            return "纯文本 / 自由阅读";
        }
        if matches!(
            state,
            PlaybackTransportState::Loading | PlaybackTransportState::Stalled
        ) {
            return "正在缓冲";
        }
        let upper = self.times.partition_point(|(time, _)| *time <= position);
        let interlude = self.anchor(position).is_some_and(|index| {
            lines
                .get(index)
                .is_some_and(|line| line.text.trim().is_empty())
                || self.entries[index].end_time.is_some_and(|end| {
                    end < position
                        && self
                            .times
                            .get(upper)
                            .map_or(f64::INFINITY, |(time, _)| *time)
                            - position
                            > 4.
                })
        });
        if upper == 0 || interlude {
            "间奏 / INSTRUMENTAL"
        } else if state == PlaybackTransportState::Playing {
            "同步播放 / LIVE"
        } else {
            "已暂停 / PAUSED"
        }
    }
}

#[derive(Default)]
pub(super) struct Follow {
    anchor: Option<usize>,
    target: Option<f32>,
    from: f32,
    elapsed: f32,
    pub offset: f32,
}
impl Follow {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    pub(super) fn manual(&mut self, offset: f32) {
        self.offset = offset;
        self.target = None;
    }
    pub(super) fn resume(&mut self) {
        self.anchor = None;
        self.target = None;
    }
    pub(super) fn frame(
        &mut self,
        anchor: Option<usize>,
        target: f32,
        dt: f32,
        reduced: bool,
        manual: bool,
    ) -> f32 {
        if manual {
            self.anchor = anchor;
            self.target = None;
            return self.offset;
        }
        if anchor.is_none() {
            self.anchor = None;
            self.target = None;
            return self.offset;
        }
        if reduced {
            self.offset = target;
            self.target = None;
            self.anchor = anchor;
            return self.offset;
        }
        if self.anchor != anchor
            || self
                .target
                .is_some_and(|value| (value - target).abs() > 0.5)
        {
            self.anchor = anchor;
            self.target = Some(target);
            self.from = self.offset;
            self.elapsed = 0.;
        }
        if let Some(to) = self.target {
            self.elapsed += dt.max(0.);
            let t = (self.elapsed / 0.46).min(1.);
            self.offset = self.from + (to - self.from) * (t * t * (3. - 2. * t));
            if t >= 1. {
                self.target = None;
            }
        }
        self.offset
    }
}

pub(super) fn display_text(text: &str) -> &str {
    if text.is_empty() { "···" } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn line(start: Option<f64>, text: &str) -> LyricLineModel {
        LyricLineModel {
            row_key: text.into(),
            start_sec: start,
            end_sec: None,
            timed: start.is_some(),
            text: text.into(),
            translation: None,
            romanization: None,
            words: vec![],
            voices: vec![],
        }
    }
    #[test]
    fn untimed_rows_do_not_steal_the_anchor_or_become_seekable() {
        let lines = [
            line(None, "注释"),
            line(Some(4.), "歌词"),
            line(None, "注释2"),
            line(Some(8.), "尾句"),
        ];
        let mut timeline = ReaderTimeline::default();
        timeline.replace(&lines);
        assert_eq!(timeline.anchor(3.), Some(1));
        assert_eq!(timeline.anchor(7.), Some(1));
        assert!(!timeline.hot(0, 5., "注释"));
        assert_eq!(
            timeline.status(&lines, 3., PlaybackTransportState::Playing),
            "间奏 / INSTRUMENTAL"
        );
        assert_eq!(
            timeline.status(&lines, 5., PlaybackTransportState::Playing),
            "同步播放 / LIVE"
        );
    }
    #[test]
    fn empty_timed_rows_are_instrumental_and_never_highlighted() {
        let lines = [
            line(Some(0.), "歌词"),
            line(Some(22.), ""),
            line(Some(27.), "尾句"),
        ];
        let mut timeline = ReaderTimeline::default();
        timeline.replace(&lines);
        assert_eq!(timeline.anchor(24.), Some(1));
        assert!(!timeline.hot(1, 24., ""));
        assert_eq!(
            timeline.status(&lines, 24., PlaybackTransportState::Paused),
            "间奏 / INSTRUMENTAL"
        );
        assert_eq!(display_text(""), "···");
    }
    #[test]
    fn plain_text_and_buffering_have_distinct_status() {
        let plain = [line(None, "第一行"), line(None, "第二行")];
        let mut timeline = ReaderTimeline::default();
        timeline.replace(&plain);
        assert_eq!(timeline.anchor(0.), None);
        assert_eq!(
            timeline.status(&plain, 0., PlaybackTransportState::Playing),
            "纯文本 / 自由阅读"
        );
        let timed = [line(Some(1.), "歌词")];
        timeline.replace(&timed);
        assert_eq!(
            timeline.status(&timed, 2., PlaybackTransportState::Loading),
            "正在缓冲"
        );
    }
    #[test]
    fn simultaneous_voices_do_not_suppress_an_overlapping_row() {
        let mut chorus = line(Some(10.), "合唱");
        chorus
            .voices
            .push(crate::playing_music::LyricVoiceLayerModel {
                voice_key: "harmony".into(),
                role: twilight_gpu_fx::lyric_fx::LyricVoiceRole::Harmony,
                lane: Default::default(),
                start_sec: Some(10.),
                end_sec: Some(16.),
                text: "远方".into(),
                words: vec![crate::playing_music::LyricWordItem {
                    text: "远方".into(),
                    start_sec: 10.,
                    end_sec: 16.,
                }],
                translation: Some("Beyond".into()),
                romanization: None,
                translation_words: vec![],
                romanization_words: vec![],
            });
        let lines = [chorus, line(Some(12.), "和声"), line(Some(18.), "尾声")];
        let mut t = ReaderTimeline::default();
        t.replace(&lines);
        assert_eq!(t.anchor(13.), Some(1));
        assert!(t.hot(0, 13., "合唱") && t.hot(1, 13., "和声"));
        assert!(!t.hot(0, 16., "合唱"));
        assert!(t.translations);
        assert_eq!(t.format(), "WORD SYNC");
    }
    #[test]
    fn follow_has_finite_motion_and_manual_reading_is_retained() {
        let mut follow = Follow::default();
        assert!((follow.frame(Some(2), 100., 0.23, false, false) - 50.).abs() < 0.001);
        assert_eq!(follow.frame(Some(2), 100., 0.23, false, false), 100.);
        follow.manual(25.);
        assert_eq!(follow.frame(Some(3), 200., 1., false, true), 25.);
        follow.resume();
        assert_eq!(follow.frame(Some(3), 200., 0.46, false, false), 200.);
    }
}
