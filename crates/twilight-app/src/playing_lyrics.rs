//! Couples asynchronous lyric reads to their transport occurrence, including A → B → A.
use twilight_pages::playing_music::{LyricLineModel, LyricWordItem};
#[derive(Default)]
pub(super) struct LoadSlot {
    token: u64,
    pub occurrence: Option<String>,
    pub attempt: usize,
    pub source: Option<twilight_core::twilight_media::lyrics::LyricSource>,
}
pub(super) const RETRY_MS: [u64; 3] = [750, 2_000, 5_000];

pub(super) fn project_desktop_line(
    (index, line): (usize, &twilight_core::twilight_media::lyrics::LyricLine),
) -> twilight_windows::desktop_lyrics::DesktopLyricsLine {
    let display = project_playing_line((index, line));
    twilight_windows::desktop_lyrics::DesktopLyricsLine {
        id: display.row_key,
        start_ms: line.time.map(|t| (t * 1000.).round() as i64),
        end_ms: line.end_time.map(|t| (t * 1000.).round() as i64),
        text: display.text,
        translation: display.translation,
        romanization: display.romanization,
        words: display
            .words
            .into_iter()
            .map(|w| twilight_windows::desktop_lyrics::DesktopLyricsWord {
                text: w.text,
                start_ms: (w.start_sec * 1000.).round() as i64,
                end_ms: (w.end_sec * 1000.).round() as i64,
            })
            .collect(),
    }
}
impl LoadSlot {
    pub fn begin(&mut self, occurrence: Option<&str>) -> u64 {
        self.token = self.token.wrapping_add(1);
        self.occurrence = occurrence.map(str::to_owned);
        self.attempt = 0;
        self.source = None;
        self.token
    }
    pub fn generation(&self) -> u64 {
        self.token
    }
    pub fn accepts(&self, token: u64, track: &str, transport: Option<&str>) -> bool {
        token == self.token && transport == Some(track)
    }
}
/// Display projection shared by the real transport and detached preview. Missing word
/// ends inherit the following word or line end, never a synthetic fixed duration.
pub(super) fn project_playing_line(
    (index, line): (usize, &twilight_core::twilight_media::lyrics::LyricLine),
) -> LyricLineModel {
    use twilight_core::twilight_media::lyrics::{
        LyricVoiceLane as Lane, LyricVoiceRole as Role, LyricWord,
    };
    use twilight_gpu_fx::lyric_fx::LyricVoiceRole;
    use twilight_pages::playing_music::{LyricVoiceLane, LyricVoiceLayerModel};
    let words = |items: &[LyricWord], end: Option<f64>| {
        items
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let mut text = w.text.clone();
                if w.space_after == Some(true) && !text.ends_with(char::is_whitespace) {
                    text.push(' ');
                }
                LyricWordItem {
                    text,
                    start_sec: w.time,
                    end_sec: [w.end_time, items.get(i + 1).map(|n| n.time), end]
                        .into_iter()
                        .flatten()
                        .find(|t| t.is_finite() && *t > w.time)
                        .unwrap_or(w.time),
                }
            })
            .collect()
    };
    LyricLineModel {
        row_key: line
            .row_key
            .clone()
            .unwrap_or_else(|| format!("live-l-{index}")),
        start_sec: line.time,
        end_sec: line.end_time,
        timed: line.timed,
        text: line.text.clone(),
        translation: line.translation.clone(),
        romanization: line.romanization.clone(),
        words: words(line.words.as_deref().unwrap_or_default(), line.end_time),
        voices: line
            .voices
            .iter()
            .flatten()
            .map(|v| LyricVoiceLayerModel {
                voice_key: v.voice_key.clone(),
                role: match v.role {
                    Role::Lead => LyricVoiceRole::Lead,
                    Role::Background => LyricVoiceRole::Background,
                    Role::Harmony => LyricVoiceRole::Harmony,
                },
                lane: match v.lane {
                    Some(Lane::Left) => LyricVoiceLane::Start,
                    Some(Lane::Right) => LyricVoiceLane::End,
                    None => LyricVoiceLane::Center,
                },
                start_sec: v.time,
                end_sec: v.end_time,
                text: v.text.clone(),
                words: words(
                    v.words.as_deref().unwrap_or_default(),
                    v.end_time.or(line.end_time),
                ),
                translation_words: words(&v.translation_words, v.end_time.or(line.end_time)),
                romanization_words: words(&v.romanization_words, v.end_time.or(line.end_time)),
                translation: v.translation.clone(),
                romanization: v.romanization.clone(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_words_share_spacing_and_missing_end_resolution() {
        let line = serde_json::from_value(
            serde_json::json!({"time":1.,"endTime":5.,"text":"one two","timed":true,
            "words":[{"time":1.,"text":"one","spaceAfter":true},{"time":3.,"text":"two"}]}),
        )
        .unwrap();
        let d = project_desktop_line((0, &line));
        assert_eq!(d.words[0].text, "one ");
        assert_eq!((d.words[0].end_ms, d.words[1].end_ms), (3000, 5000));
    }
    #[test]
    fn crossing_tracks_and_returning_cannot_restore_an_old_read() {
        let mut pending = LoadSlot::default();
        let first = pending.begin(Some("entry"));
        let second = pending.begin(Some("entry"));
        let third = pending.begin(Some("entry"));
        assert!(!pending.accepts(first, "A", Some("A")));
        assert!(!pending.accepts(second, "B", Some("A")));
        assert!(!pending.accepts(third, "A", None));
        assert!(pending.accepts(third, "A", Some("A")));
    }
    #[test]
    fn projected_duet_preserves_identity_lanes_word_spacing_and_ends() {
        use twilight_pages::playing_music::LyricVoiceLane as Lane;
        let line=serde_json::from_value(serde_json::json!({"time":1.,"endTime":4.,"text":"a b","timed":true,"rowKey":"singer-pair",
            "voices":[{"voiceKey":"one","role":"lead","lane":"left","text":"a b","words":[{"time":1.,"text":"a","spaceAfter":true},{"time":2.5,"text":"b"}]},
            {"voiceKey":"two","role":"background","lane":"right","text":"echo","romanization":"e-ko"}]})).unwrap();
        let result = project_playing_line((0, &line));
        assert_eq!(result.row_key, "singer-pair");
        assert_eq!(result.voices[0].lane, Lane::Start);
        assert_eq!(result.voices[1].lane, Lane::End);
        assert_eq!(result.voices[1].romanization.as_deref(), Some("e-ko"));
        let w = &result.voices[0].words;
        assert_eq!(w[0].text, "a ");
        assert_eq!((w[0].end_sec, w[1].end_sec), (2.5, 4.));
    }
}
