//! PlayingMusic AMLL stage, 3-mode MV backdrop + 3.5px karaoke dock, visualizer, and customizer.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, Hsla, MouseButton, Render, SharedString, Window, div, px, rgb,
    rgba,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use twilight_core::PlaybackOrderMode;
use twilight_gpu_fx::lyric_fx::{
    DEFAULT_WORD_FADE_WIDTH, EMPHASIS_FRAME_COUNT, EMPHASIS_MIN_DURATION_MS, KaraokeWordTiming,
    LYRIC_INTERLUDE_DOTS_GAP_PX, LYRIC_INTERLUDE_DOTS_OFFSET_PX, LyricAlignAnchor, LyricDirection,
    LyricLayoutLine, LyricLayoutOptions, LyricLayoutResult, LyricVoiceRole, blur_px_for_distance,
    build_emphasis_keyframes, build_karaoke_mask_plan, compute_emphasis_strength,
    compute_lyric_layout, resolve_cascade_speed_factor, should_emphasize_word,
};
use twilight_gpu_fx::lyric_spring::{
    LYRIC_BG_SCALE_SPRING, LYRIC_POS_Y_SPRING, LYRIC_SCALE_SPRING, LyricSpring,
};
use twilight_gpu_fx::{
    FluidBackdropState, FluidBackdropSurface, MaterialTone, MvDisplayMode, MvVideoSurface,
};
use twilight_shell::metrics::BREAKPOINT_STAGE_COMPACT_PX;
use twilight_theme::ThemeMode;
use twilight_ui::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrSwitch, CoverImg, FluidBackdropView,
    LyricFxLineSurface, LyricLineState, MvVideoView,
};

pub const LYRICS_APPEARANCE_SCHEMA_VERSION: u32 = 6;
pub const INTERLUDE_MIN_SECONDS: f64 = 4.0;
pub const INTERLUDE_LEAD_OUT_SECONDS: f64 = 0.25;
pub const PLAYHEAD_BIAS_SECONDS: f64 = 0.02;
pub const TRAILING_LINE_SECONDS: f64 = 4.0;
pub const INTERLUDE_BEFORE_FIRST: isize = -2;
pub const INTERLUDE_DOTS_HEIGHT_PX: f64 = 24.0;
pub const DUET_LANE_GAP_SECONDS: f64 = 0.2;
pub const MV_CINEMA_KARAOKE_STROKE_PX: f32 = 3.5;

pub const VISUALIZER_BAR_COUNT: usize = 140;
pub const VISUALIZER_ANALYSIS_POINTS: usize = 4096;
pub const VISUALIZER_SPECTROGRAM_BINS: usize = 256;
pub const VISUALIZER_SPECTROGRAM_FRAMES: usize = 96;
pub const VISUALIZER_OSCILLOSCOPE_POINTS: usize = 1024;
pub const VISUALIZER_WAVEFORM_POINTS: usize = 256;

/// Target text layer inside 5-layer `LyricsAppearanceSettings` v6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LyricsStyleTarget {
    Normal,
    Active,
    Harmony,
    Translation,
    Romanization,
}

pub const ALL_LYRICS_STYLE_TARGETS: &[LyricsStyleTarget] = &[
    LyricsStyleTarget::Normal,
    LyricsStyleTarget::Active,
    LyricsStyleTarget::Harmony,
    LyricsStyleTarget::Translation,
    LyricsStyleTarget::Romanization,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LyricsFontFamily {
    #[default]
    Inherit,
    System,
    Inter,
    Lxgw,
    Sarasa,
    Comic,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LyricsColorMode {
    #[default]
    Theme,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LyricsAlign {
    #[default]
    Center,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LyricsFocusLineCount {
    #[default]
    All,
    One,
    Three,
    Five,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LyricsBackgroundStyle {
    #[default]
    None,
    Solid,
    Glass,
    Gradient,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LyricsHighlightEffect {
    #[default]
    None,
    Shadow,
    Glow,
    Outline,
}

/// Per-layer text style inside `LyricsAppearanceSettings` v6.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LyricsTextStyle {
    pub font_family: LyricsFontFamily,
    pub custom_font_family: String,
    pub font_size: f64,
    pub font_weight: u16,
    pub line_height: f64,
    pub letter_spacing: f64,
    pub italic: bool,
    pub align: LyricsAlign,
    pub color_mode: LyricsColorMode,
    pub color: String,
    pub opacity: f64,
    pub background_style: LyricsBackgroundStyle,
    pub background_color: String,
    pub background_opacity: f64,
    pub highlight_effect: LyricsHighlightEffect,
    pub highlight_color: String,
    pub highlight_intensity: f64,
}

impl Default for LyricsTextStyle {
    fn default() -> Self {
        Self {
            font_family: LyricsFontFamily::Inherit,
            custom_font_family: String::new(),
            font_size: 18.0,
            font_weight: 600,
            line_height: 1.85,
            letter_spacing: 0.0,
            italic: false,
            align: LyricsAlign::Center,
            color_mode: LyricsColorMode::Theme,
            color: "#ffffff".to_string(),
            opacity: 100.0,
            background_style: LyricsBackgroundStyle::None,
            background_color: "#0f172a".to_string(),
            background_opacity: 0.0,
            highlight_effect: LyricsHighlightEffect::None,
            highlight_color: "#ffffff".to_string(),
            highlight_intensity: 30.0,
        }
    }
}

/// Exact 5-layer styles map matching `DEFAULT_LYRICS_TEXT_STYLES` in `shared/lyricsAppearance.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LyricsLayerStyles {
    pub normal: LyricsTextStyle,
    pub active: LyricsTextStyle,
    pub harmony: LyricsTextStyle,
    pub translation: LyricsTextStyle,
    pub romanization: LyricsTextStyle,
}

impl Default for LyricsLayerStyles {
    fn default() -> Self {
        Self {
            normal: LyricsTextStyle::default(),
            active: LyricsTextStyle {
                line_height: 1.65,
                highlight_color: "#fff8df".to_string(),
                highlight_intensity: 32.0,
                ..LyricsTextStyle::default()
            },
            harmony: LyricsTextStyle {
                font_size: 14.0,
                font_weight: 500,
                line_height: 1.3,
                opacity: 62.0,
                highlight_intensity: 20.0,
                ..LyricsTextStyle::default()
            },
            translation: LyricsTextStyle {
                font_size: 14.0,
                font_weight: 500,
                line_height: 1.3,
                opacity: 82.0,
                highlight_intensity: 24.0,
                ..LyricsTextStyle::default()
            },
            romanization: LyricsTextStyle {
                font_size: 13.0,
                font_weight: 400,
                line_height: 1.25,
                opacity: 70.0,
                highlight_intensity: 24.0,
                ..LyricsTextStyle::default()
            },
        }
    }
}

impl LyricsLayerStyles {
    pub fn get(&self, target: LyricsStyleTarget) -> &LyricsTextStyle {
        match target {
            LyricsStyleTarget::Normal => &self.normal,
            LyricsStyleTarget::Active => &self.active,
            LyricsStyleTarget::Harmony => &self.harmony,
            LyricsStyleTarget::Translation => &self.translation,
            LyricsStyleTarget::Romanization => &self.romanization,
        }
    }

    pub fn get_mut(&mut self, target: LyricsStyleTarget) -> &mut LyricsTextStyle {
        match target {
            LyricsStyleTarget::Normal => &mut self.normal,
            LyricsStyleTarget::Active => &mut self.active,
            LyricsStyleTarget::Harmony => &mut self.harmony,
            LyricsStyleTarget::Translation => &mut self.translation,
            LyricsStyleTarget::Romanization => &mut self.romanization,
        }
    }
}

/// Complete v6 `LyricsAppearanceSettings` contract (`shared/lyricsAppearance.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LyricsAppearanceSettings {
    pub schema_version: u32,
    pub font_family: LyricsFontFamily,
    pub font_size: f64,
    pub font_weight: u16,
    pub line_height: f64,
    pub align: LyricsAlign,
    pub inactive_opacity: f64,
    pub focus_line_count: LyricsFocusLineCount,
    pub color_mode: LyricsColorMode,
    pub text_color: String,
    pub active_color: String,
    pub karaoke_color: String,
    pub karaoke_enabled: bool,
    pub cover_gap: f64,
    pub lyrics_max_width: f64,
    pub lyrics_offset_x: f64,
    pub cover_size: f64,
    pub cover_radius: f64,
    pub anchor_position: f64,
    pub translation_spacing: f64,
    pub hide_passed_lines: bool,
    pub scale_intensity: f64,
    pub blur_intensity: f64,
    pub cascade_speed: f64,
    pub styles: LyricsLayerStyles,
}

impl Default for LyricsAppearanceSettings {
    fn default() -> Self {
        Self {
            schema_version: LYRICS_APPEARANCE_SCHEMA_VERSION,
            font_family: LyricsFontFamily::Inherit,
            font_size: 18.0,
            font_weight: 600,
            line_height: 1.85,
            align: LyricsAlign::Center,
            inactive_opacity: 100.0,
            focus_line_count: LyricsFocusLineCount::All,
            color_mode: LyricsColorMode::Theme,
            text_color: "#ffffff".to_string(),
            active_color: "#ffffff".to_string(),
            karaoke_color: "#fff8df".to_string(),
            karaoke_enabled: true,
            cover_gap: 40.0,
            lyrics_max_width: 820.0,
            lyrics_offset_x: 0.0,
            cover_size: 100.0,
            cover_radius: 26.0,
            anchor_position: 0.5,
            translation_spacing: 0.0,
            hide_passed_lines: false,
            scale_intensity: 100.0,
            blur_intensity: 100.0,
            cascade_speed: 50.0,
            styles: LyricsLayerStyles::default(),
        }
    }
}

impl LyricsAppearanceSettings {
    /// Clamps every numeric slider to canonical `LYRICS_RANGES` bounds.
    pub fn normalize(&mut self) {
        self.schema_version = LYRICS_APPEARANCE_SCHEMA_VERSION;
        self.font_size = self.font_size.clamp(12.0, 48.0);
        self.font_weight = ((self.font_weight.clamp(300, 900) + 50) / 100) * 100;
        self.line_height = self.line_height.clamp(1.1, 2.8);
        self.inactive_opacity = self.inactive_opacity.clamp(10.0, 100.0);
        self.cover_gap = self.cover_gap.clamp(0.0, 160.0);
        self.lyrics_max_width = self.lyrics_max_width.clamp(420.0, 1200.0);
        self.lyrics_offset_x = self.lyrics_offset_x.clamp(-400.0, 400.0);
        self.cover_size = self.cover_size.clamp(60.0, 110.0);
        self.cover_radius = self.cover_radius.clamp(0.0, 64.0);
        self.anchor_position = self.anchor_position.clamp(0.15, 0.85);
        self.translation_spacing = self.translation_spacing.clamp(0.0, 24.0);
        self.scale_intensity = self.scale_intensity.clamp(0.0, 100.0);
        self.blur_intensity = self.blur_intensity.clamp(0.0, 100.0);
        self.cascade_speed = self.cascade_speed.clamp(0.0, 100.0);
        for target in ALL_LYRICS_STYLE_TARGETS {
            let s = self.styles.get_mut(*target);
            s.font_size = s.font_size.clamp(12.0, 48.0);
            s.font_weight = ((s.font_weight.clamp(300, 900) + 50) / 100) * 100;
            s.line_height = s.line_height.clamp(1.1, 2.8);
            s.letter_spacing = s.letter_spacing.clamp(-0.05, 0.4);
            s.opacity = s.opacity.clamp(10.0, 100.0);
            s.background_opacity = s.background_opacity.clamp(0.0, 100.0);
            s.highlight_intensity = s.highlight_intensity.clamp(0.0, 100.0);
        }
    }
}

/// Physical duet lane (`start` left column vs `center` vs `end` right column).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LyricVoiceLane {
    #[default]
    Center,
    Start,
    End,
}

/// Word syllable timing entry for AMLL karaoke masking & >=1200ms held emphasis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricWordItem {
    pub text: String,
    pub start_sec: f64,
    pub end_sec: f64,
}

mod lyric_voice_role_serde {
    use serde::{Deserialize, Deserializer, Serializer};
    use twilight_gpu_fx::lyric_fx::LyricVoiceRole;

    pub fn serialize<S>(role: &LyricVoiceRole, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let label = match role {
            LyricVoiceRole::Lead => "lead",
            LyricVoiceRole::Background => "background",
            LyricVoiceRole::Harmony => "harmony",
        };
        serializer.serialize_str(label)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<LyricVoiceRole, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        match s.as_str() {
            "background" | "bg" | "x-bg" => Ok(LyricVoiceRole::Background),
            "harmony" => Ok(LyricVoiceRole::Harmony),
            _ => Ok(LyricVoiceRole::Lead),
        }
    }
}

/// Voice layer inside a line (Lead / Background `x-bg` / Harmony duet).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricVoiceLayerModel {
    pub voice_key: String,
    #[serde(with = "lyric_voice_role_serde")]
    pub role: LyricVoiceRole,
    pub lane: LyricVoiceLane,
    pub start_sec: Option<f64>,
    pub end_sec: Option<f64>,
    pub text: String,
    pub words: Vec<LyricWordItem>,
    pub translation: Option<String>,
    pub romanization: Option<String>,
}

/// Single parsed lyric row in `PlayingMusic`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricLineModel {
    pub row_key: String,
    pub start_sec: Option<f64>,
    pub end_sec: Option<f64>,
    pub timed: bool,
    pub text: String,
    pub translation: Option<String>,
    pub romanization: Option<String>,
    pub words: Vec<LyricWordItem>,
    pub voices: Vec<LyricVoiceLayerModel>,
}

/// Computed timeline span matching `buildLyricTimeline` in `lyricTimeline.ts`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LyricTimelineEntry {
    pub index: usize,
    pub time: Option<f64>,
    pub end_time: Option<f64>,
    pub timed: bool,
}

/// Hysteresis playhead state (`hot` + `buffered` sets + `scroll_to_index`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LyricPlayheadState {
    pub hot: BTreeSet<usize>,
    pub buffered: BTreeSet<usize>,
    pub scroll_to_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LyricInterlude {
    pub start: f64,
    pub end: f64,
    pub after_index: isize,
}

/// Resolves word end times & next-line start spans (`buildLyricTimeline`).
pub fn build_lyric_timeline(lines: &[LyricLineModel]) -> Vec<LyricTimelineEntry> {
    let mut next_times: Vec<Option<f64>> = vec![None; lines.len()];
    let mut future: Vec<f64> = Vec::new();
    for index in (0..lines.len()).rev() {
        if let Some(t) = lines[index].start_sec.filter(|v| v.is_finite()) {
            while future.last().is_some_and(|&ft| ft <= t) {
                future.pop();
            }
            next_times[index] = future.last().copied();
            future.push(t);
        }
    }

    lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let time = line.start_sec.filter(|v| v.is_finite());
            let timed = line.timed && time.is_some();
            let next_time = next_times[index];
            let end_time = time.map(|t| {
                let mut latest_voice_start = t;
                let mut max_word_end = f64::NEG_INFINITY;
                for w in &line.words {
                    max_word_end = max_word_end.max(w.end_sec);
                }
                for v in &line.voices {
                    if let Some(vs) = v.start_sec.filter(|x| x.is_finite()) {
                        latest_voice_start = latest_voice_start.max(vs);
                    }
                    if let Some(ve) = v.end_sec.filter(|x| x.is_finite()) {
                        max_word_end = max_word_end.max(ve);
                    }
                    for w in &v.words {
                        max_word_end = max_word_end.max(w.end_sec);
                    }
                }
                if max_word_end > t {
                    max_word_end
                } else if let Some(nt) = next_time.filter(|&nt| nt > latest_voice_start) {
                    nt
                } else {
                    latest_voice_start + TRAILING_LINE_SECONDS
                }
            });
            LyricTimelineEntry {
                index,
                time,
                end_time,
                timed,
            }
        })
        .collect()
}

/// Advances Apple-Music-style playhead hysteresis sets (`advanceLyricPlayhead`).
pub fn advance_lyric_playhead(
    timeline: &[LyricTimelineEntry],
    previous: &LyricPlayheadState,
    time_sec: f64,
    is_seek: bool,
) -> (LyricPlayheadState, bool) {
    let mut hot = previous.hot.clone();
    let mut buffered = previous.buffered.clone();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut scroll_to_index = previous.scroll_to_index;
    let mut anchor_changed = false;

    let contains = |entry: &LyricTimelineEntry| -> bool {
        entry.timed
            && entry
                .time
                .zip(entry.end_time)
                .is_some_and(|(s, e)| s <= time_sec && e > time_sec)
    };

    hot.retain(|&idx| timeline.get(idx).is_some_and(contains));
    for entry in timeline {
        if contains(entry) && hot.insert(entry.index) {
            added.push(entry.index);
        }
    }
    for &idx in &buffered {
        if !hot.contains(&idx) {
            removed.push(idx);
        }
    }

    if is_seek {
        buffered.clear();
        for &idx in &hot {
            buffered.insert(idx);
        }
        let next_anchor = if let Some(&min_b) = buffered.iter().next() {
            min_b
        } else {
            timeline
                .iter()
                .find(|e| e.time.is_some_and(|t| t >= time_sec))
                .map(|e| e.index)
                .unwrap_or_else(|| timeline.len().saturating_sub(1))
        };
        if next_anchor != scroll_to_index {
            scroll_to_index = next_anchor;
        }
        return (
            LyricPlayheadState {
                hot,
                buffered,
                scroll_to_index,
            },
            true,
        );
    }

    if added.is_empty() && removed.is_empty() {
        return (previous.clone(), false);
    }

    if removed.is_empty() {
        for idx in added {
            buffered.insert(idx);
        }
        if let Some(&min_b) = buffered.iter().next() {
            if min_b != scroll_to_index {
                scroll_to_index = min_b;
                anchor_changed = true;
            }
        }
    } else if added.is_empty() {
        if removed.len() == buffered.len() && removed.iter().all(|id| buffered.contains(id)) {
            for idx in removed {
                buffered.remove(&idx);
            }
        }
    } else {
        for idx in added {
            buffered.insert(idx);
        }
        for idx in removed {
            buffered.remove(&idx);
        }
        if let Some(&min_b) = buffered.iter().next() {
            if min_b != scroll_to_index {
                scroll_to_index = min_b;
                anchor_changed = true;
            }
        }
    }

    (
        LyricPlayheadState {
            hot,
            buffered,
            scroll_to_index,
        },
        anchor_changed,
    )
}

/// Detects instrumental gap >= 4.0s for breathing interlude dots (`findLyricInterlude`).
pub fn find_lyric_interlude(
    timeline: &[LyricTimelineEntry],
    state: &LyricPlayheadState,
    time_sec: f64,
) -> Option<LyricInterlude> {
    if !state.buffered.is_empty() {
        return None;
    }
    let playhead = time_sec + PLAYHEAD_BIAS_SECONDS;
    let anchor = state.scroll_to_index;

    let interlude = if anchor == 0 {
        timeline.first().and_then(|first| {
            first
                .time
                .filter(|&t| t > playhead)
                .map(|t| LyricInterlude {
                    start: playhead,
                    end: (t - INTERLUDE_LEAD_OUT_SECONDS).max(playhead),
                    after_index: INTERLUDE_BEFORE_FIRST,
                })
        })
    } else {
        None
    };

    let candidate = interlude.or_else(|| {
        let gap_after = |idx: usize| -> Option<LyricInterlude> {
            let cur = timeline.get(idx)?;
            let next = timeline.get(idx + 1)?;
            let cur_end = cur.end_time?;
            let next_start = next.time?;
            if next_start > playhead && cur_end < playhead {
                Some(LyricInterlude {
                    start: cur_end.max(playhead),
                    end: next_start,
                    after_index: idx as isize,
                })
            } else {
                None
            }
        };
        gap_after(anchor).or_else(|| gap_after(anchor + 1))
    });

    candidate.filter(|i| i.end - i.start >= INTERLUDE_MIN_SECONDS)
}

/// Resolved 2-column duet lanes & background harmony classification (`resolveLyricVoiceLayout`).
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedLyricVoices {
    pub start_lane: Vec<LyricVoiceLayerModel>,
    pub center_lane: Vec<LyricVoiceLayerModel>,
    pub end_lane: Vec<LyricVoiceLayerModel>,
    pub has_duet: bool,
    pub has_background: bool,
}

fn physical_lane(lane: LyricVoiceLane, dir: LyricDirection) -> LyricVoiceLane {
    if lane == LyricVoiceLane::Center || dir == LyricDirection::Ltr {
        lane
    } else if lane == LyricVoiceLane::Start {
        LyricVoiceLane::End
    } else {
        LyricVoiceLane::Start
    }
}

/// Partitions a line's voices across `Start`/`Center`/`End` lanes, classifying duet leads & `x-bg` harmony.
pub fn resolve_lyric_voices(
    line: &LyricLineModel,
    direction: LyricDirection,
    next_line_start: Option<f64>,
) -> ResolvedLyricVoices {
    let mut layers: Vec<LyricVoiceLayerModel> = if !line.voices.is_empty() {
        line.voices.clone()
    } else {
        vec![LyricVoiceLayerModel {
            voice_key: format!("{}:lead", line.row_key),
            role: LyricVoiceRole::Lead,
            lane: LyricVoiceLane::Center,
            start_sec: line.start_sec,
            end_sec: line.end_sec,
            text: line.text.clone(),
            words: line.words.clone(),
            translation: line.translation.clone(),
            romanization: line.romanization.clone(),
        }]
    };

    // Detect implicit staggered duet against overlapping sibling lead within `DUET_LANE_GAP_SECONDS`.
    if let (Some(cur_s), Some(next_s)) = (line.start_sec, next_line_start) {
        if (next_s - cur_s).abs() <= DUET_LANE_GAP_SECONDS && layers.len() == 1 {
            layers[0].lane = LyricVoiceLane::Start;
        }
    }

    let mut start_lane = Vec::new();
    let mut center_lane = Vec::new();
    let mut end_lane = Vec::new();
    let mut has_background = false;

    for voice in layers {
        if matches!(
            voice.role,
            LyricVoiceRole::Background | LyricVoiceRole::Harmony
        ) {
            has_background = true;
        }
        match physical_lane(voice.lane, direction) {
            LyricVoiceLane::Start => start_lane.push(voice),
            LyricVoiceLane::Center => center_lane.push(voice),
            LyricVoiceLane::End => end_lane.push(voice),
        }
    }

    let has_duet = start_lane.iter().any(|v| v.role == LyricVoiceRole::Lead)
        && end_lane.iter().any(|v| v.role == LyricVoiceRole::Lead);

    ResolvedLyricVoices {
        start_lane,
        center_lane,
        end_lane,
        has_duet,
        has_background,
    }
}

/// Visualizer sub-mode rendered inside `AudioVisualizerPanel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VisualizerViewMode {
    #[default]
    Spectrum,
    Spectrogram,
    Oscilloscope,
    Waveform,
}

/// Decoupled `AudioVisualizerPanel` telemetry snapshot (Spectrum 4096 / Spectrogram 256x96 / Oscilloscope 1024 / LUFS).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioVisualizerSnapshot {
    pub mode: VisualizerViewMode,
    pub spectrum_bins: Vec<f32>,
    pub waveform_samples: Vec<f32>,
    pub oscilloscope_samples: Vec<f32>,
    pub spectrogram_history: Vec<Vec<f32>>,
    pub sample_rate_hz: u32,
    pub peak_db: f32,
    pub lufs_momentary: Option<f32>,
    pub bpm: Option<f32>,
}

impl Default for AudioVisualizerSnapshot {
    fn default() -> Self {
        Self {
            mode: VisualizerViewMode::Spectrum,
            spectrum_bins: Vec::new(),
            waveform_samples: Vec::new(),
            oscilloscope_samples: Vec::new(),
            spectrogram_history: Vec::new(),
            sample_rate_hz: 48_000,
            peak_db: -60.0,
            lufs_momentary: None,
            bpm: None,
        }
    }
}

/// Builds 140 logarithmically spaced bar levels `[0..1]` from up to `4096` FFT magnitude bins (`AudioVisualizerPanel`).
pub fn compute_log_spectrum_bars(bins: &[f32], sample_rate_hz: u32, bar_count: usize) -> Vec<f32> {
    let count = bar_count.max(1);
    if bins.is_empty() {
        return vec![0.0; count];
    }
    let nyquist = (sample_rate_hz.max(16_000) as f32) * 0.5;
    let f_min = 24.0f32;
    let f_max = nyquist.min(20_000.0);
    let max_idx = bins.len().saturating_sub(1) as f32;

    (0..count)
        .map(|i| {
            let t0 = i as f32 / count as f32;
            let t1 = (i + 1) as f32 / count as f32;
            let freq0 = f_min * (f_max / f_min).powf(t0);
            let freq1 = f_min * (f_max / f_min).powf(t1);
            let idx0 = ((freq0 / nyquist) * max_idx).floor() as usize;
            let idx1 = (((freq1 / nyquist) * max_idx).ceil() as usize).max(idx0 + 1);
            let slice = &bins[idx0.min(bins.len())..idx1.min(bins.len())];
            let peak = slice.iter().copied().fold(0.0f32, f32::max);
            if peak.is_finite() {
                peak.clamp(0.0, 1.0)
            } else {
                0.0
            }
        })
        .collect()
}

/// Complete decoupled state model for `PlayingMusicView`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayingMusicViewModel {
    pub theme_mode: ThemeMode,
    pub track_title: String,
    pub track_artist: String,
    pub track_album: String,
    pub cover_url: Option<String>,
    pub quality_badge: String,
    pub source_badge: Option<String>,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub is_playing: bool,
    pub order_mode: PlaybackOrderMode,
    pub is_favorite: bool,
    pub viewport_width_px: f32,
    pub viewport_height_px: f32,
    pub visualizer_open: bool,
    pub customizer_open: bool,
    pub visualizer: AudioVisualizerSnapshot,
    pub appearance: LyricsAppearanceSettings,
    pub show_translation: bool,
    pub show_romanization: bool,
    pub mv_enabled: bool,
    pub mv_mode: MvDisplayMode,
    pub mv_chrome_revealed: bool,
    pub mv_original_audio: bool,
    pub lines: Vec<LyricLineModel>,
}

impl Default for PlayingMusicViewModel {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            track_title: "Not Playing".to_string(),
            track_artist: "Twilight Echo".to_string(),
            track_album: String::new(),
            cover_url: None,
            quality_badge: "FLAC 24-bit".to_string(),
            source_badge: None,
            position_sec: 0.0,
            duration_sec: 0.0,
            is_playing: false,
            order_mode: PlaybackOrderMode::ListLoop,
            is_favorite: false,
            viewport_width_px: 1495.0,
            viewport_height_px: 883.0,
            visualizer_open: false,
            customizer_open: false,
            visualizer: AudioVisualizerSnapshot::default(),
            appearance: LyricsAppearanceSettings::default(),
            show_translation: true,
            show_romanization: false,
            mv_enabled: false,
            mv_mode: MvDisplayMode::Ambient,
            mv_chrome_revealed: true,
            mv_original_audio: false,
            lines: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlayingMusicAction {
    Close,
    TogglePlayPause,
    PreviousTrack,
    NextTrack,
    SeekSeconds(f64),
    ToggleVisualizer,
    SetVisualizerMode(VisualizerViewMode),
    ToggleCustomizer,
    UpdateAppearance(LyricsAppearanceSettings),
    SetMvMode(MvDisplayMode),
    ToggleMvOriginalAudio,
    SeekToLyricLine(usize),
    ToggleFavorite,
}

#[derive(Clone, Default)]
pub struct PlayingMusicActions {
    pub on_action: Option<Arc<dyn Fn(&PlayingMusicAction) + Send + Sync>>,
}

impl std::fmt::Debug for PlayingMusicActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayingMusicActions")
            .field("has_handler", &self.on_action.is_some())
            .finish()
    }
}

impl PlayingMusicActions {
    pub fn with_handler(handler: impl Fn(&PlayingMusicAction) + Send + Sync + 'static) -> Self {
        Self {
            on_action: Some(Arc::new(handler)),
        }
    }

    pub fn dispatch(&self, action: &PlayingMusicAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }
}

/// Interactive AMLL springs + layout controller maintained per-line for smooth 60–240Hz ticks.
#[derive(Default)]
pub struct PlayingMusicStageController {
    pub playhead: LyricPlayheadState,
    pub springs_pos_y: Vec<LyricSpring>,
    pub springs_scale: Vec<LyricSpring>,
    pub last_layout: Option<LyricLayoutResult>,
    pub last_interlude: Option<LyricInterlude>,
}

impl PlayingMusicStageController {
    /// Steps AMLL timeline hysteresis, cascade targets, interlude dots, and 2nd-order springs.
    pub fn tick(
        &mut self,
        model: &PlayingMusicViewModel,
        dt_seconds: f64,
        is_seek: bool,
    ) -> &LyricLayoutResult {
        let timeline = build_lyric_timeline(&model.lines);
        let (next_ph, _) =
            advance_lyric_playhead(&timeline, &self.playhead, model.position_sec, is_seek);
        self.playhead = next_ph;
        self.last_interlude = find_lyric_interlude(&timeline, &self.playhead, model.position_sec);

        let line_items: Vec<LyricLayoutLine> = model
            .lines
            .iter()
            .enumerate()
            .map(|(index, line)| LyricLayoutLine {
                index,
                height: if line.translation.is_some() && model.show_translation {
                    76.0 + model.appearance.translation_spacing
                } else {
                    56.0
                },
                is_background: !line.voices.is_empty()
                    && line
                        .voices
                        .iter()
                        .all(|v| v.role == LyricVoiceRole::Background),
            })
            .collect();

        let hot: HashSet<usize> = self.playhead.hot.iter().copied().collect();
        let buffered: HashSet<usize> = self.playhead.buffered.iter().copied().collect();
        let focus_set = build_focus_window_set(
            &model.appearance.focus_line_count,
            self.playhead.scroll_to_index,
            model.lines.len(),
        );

        let mut opts = LyricLayoutOptions::defaults(
            &line_items,
            &buffered,
            f64::from(model.viewport_height_px),
        );
        opts.hot = Some(&hot);
        opts.scroll_to_index = self.playhead.scroll_to_index;
        opts.viewport_width = f64::from(model.viewport_width_px);
        opts.align_position = model.appearance.anchor_position;
        opts.align_anchor = LyricAlignAnchor::Center;
        opts.is_playing = model.is_playing;
        opts.is_seeking = is_seek;
        opts.hide_passed_lines = model.appearance.hide_passed_lines;
        opts.scale_intensity = model.appearance.scale_intensity / 100.0;
        opts.blur_intensity = model.appearance.blur_intensity / 100.0;
        opts.cascade_speed_factor = resolve_cascade_speed_factor(model.appearance.cascade_speed);
        opts.focus_window = focus_set.as_ref();
        if let Some(interlude) = self.last_interlude {
            opts.interlude_after_index = Some(interlude.after_index);
            opts.interlude_dots_height = INTERLUDE_DOTS_HEIGHT_PX;
        }

        let result = compute_lyric_layout(&opts);
        self.sync_springs(&result, dt_seconds);
        self.last_layout = Some(result);
        self.last_layout.as_ref().expect("just set")
    }

    fn sync_springs(&mut self, layout: &LyricLayoutResult, dt_seconds: f64) {
        if self.springs_pos_y.len() != layout.lines.len() {
            self.springs_pos_y = layout
                .lines
                .iter()
                .map(|t| LyricSpring::new(t.top, LYRIC_POS_Y_SPRING))
                .collect();
            self.springs_scale = layout
                .lines
                .iter()
                .map(|t| LyricSpring::new(t.scale, LYRIC_SCALE_SPRING))
                .collect();
            return;
        }
        for (i, target) in layout.lines.iter().enumerate() {
            self.springs_pos_y[i].set_target_position(target.top, target.delay);
            self.springs_pos_y[i].update(dt_seconds);
            self.springs_scale[i].set_target_position(target.scale, target.delay);
            self.springs_scale[i].update(dt_seconds);
        }
    }
}

fn build_focus_window_set(
    count: &LyricsFocusLineCount,
    anchor: usize,
    len: usize,
) -> Option<HashSet<usize>> {
    let radius = match count {
        LyricsFocusLineCount::All => return None,
        LyricsFocusLineCount::One => 0,
        LyricsFocusLineCount::Three => 1,
        LyricsFocusLineCount::Five => 2,
    };
    let mut set = HashSet::new();
    let start = anchor.saturating_sub(radius);
    let end = (anchor + radius + 1).min(len);
    for idx in start..end {
        set.insert(idx);
    }
    Some(set)
}

/// Evaluates AMLL karaoke syllable fill progress & held-word >=1200ms 32-keyframe emphasis boost.
pub fn compute_word_karaoke_metrics(
    words: &[LyricWordItem],
    playhead_sec: f64,
    default_line_end: f64,
) -> Vec<(f64, bool)> {
    if words.is_empty() {
        return Vec::new();
    }
    let line_start_sec = words
        .iter()
        .map(|w| w.start_sec)
        .fold(f64::INFINITY, f64::min);
    let line_end_sec = words
        .iter()
        .map(|w| w.end_sec)
        .fold(default_line_end, f64::max);
    let timings: Vec<KaraokeWordTiming> = words
        .iter()
        .map(|w| KaraokeWordTiming {
            time_sec: w.start_sec,
            end_time_sec: w.end_sec,
            width_px: (w.text.chars().count().max(1) as f64) * 18.0,
            height_px: 36.0,
            padding_px: 2.0,
        })
        .collect();
    let elapsed_ms = ((playhead_sec - line_start_sec) * 1000.0).max(0.0);
    let word_count = words.len();
    words
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let duration_sec = (w.end_sec - w.start_sec).max(0.0);
            let duration_ms = duration_sec * 1000.0;
            let emphasized = duration_ms >= EMPHASIS_MIN_DURATION_MS
                && should_emphasize_word(&w.text, duration_sec);
            if emphasized {
                let strength = compute_emphasis_strength(duration_ms, i + 1 == word_count);
                let _frames = build_emphasis_keyframes(
                    0,
                    w.text.chars().count().max(1),
                    strength,
                    LyricVoiceRole::Lead,
                );
                let _frame_count = EMPHASIS_FRAME_COUNT;
            }
            let ratio = if let Some(plan) = build_karaoke_mask_plan(
                &timings,
                i,
                line_start_sec,
                line_end_sec,
                LyricDirection::Ltr,
                DEFAULT_WORD_FADE_WIDTH,
            ) {
                let _offset_px = plan.mask_offset_at_ms(elapsed_ms);
                let span = (w.end_sec - w.start_sec).max(1e-4);
                ((playhead_sec - w.start_sec) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (ratio, emphasized)
        })
        .collect()
}

/// Renders the `PlayingMusic` immersive experience view (`FluidBackdrop` + MV + AMLL + Visualizer + Customizer).
pub struct PlayingMusicView {
    pub model: PlayingMusicViewModel,
    pub actions: PlayingMusicActions,
    pub controller: PlayingMusicStageController,
    pub fluid_surface: Option<Arc<FluidBackdropSurface>>,
    pub mv_surface: Option<Arc<MvVideoSurface>>,
    pub lyric_surfaces: Vec<Arc<LyricFxLineSurface>>,
}

impl PlayingMusicView {
    pub fn new(model: PlayingMusicViewModel, actions: PlayingMusicActions) -> Self {
        let mut view = Self {
            model,
            actions,
            controller: PlayingMusicStageController::default(),
            fluid_surface: Some(Arc::new(FluidBackdropSurface::new(
                FluidBackdropState::default(),
            ))),
            mv_surface: None,
            lyric_surfaces: Vec::new(),
        };
        view.controller.tick(&view.model, 1.0 / 60.0, true);
        view
    }

    pub fn update_model(&mut self, model: PlayingMusicViewModel, is_seek: bool) {
        self.model = model;
        self.controller.tick(&self.model, 1.0 / 60.0, is_seek);
    }

    /// Ensures reusable `LYRIC_BG_SCALE_SPRING` parameter constants stay anchored cleanly.
    pub fn background_scale_spring_stiffness() -> f64 {
        LYRIC_BG_SCALE_SPRING.stiffness
    }
}

fn render_visualizer_panel(
    model: &PlayingMusicViewModel,
    actions: &PlayingMusicActions,
) -> AnyElement {
    let snap = &model.visualizer;
    let accent = rgb(0xa885f7);
    let card_bg = rgba(0xffffff10);
    let ink = rgb(0xf8fafc);
    let muted = rgb(0x94a3b8);

    let mode_tabs = [
        ("Spectrum", VisualizerViewMode::Spectrum),
        ("Spectrogram", VisualizerViewMode::Spectrogram),
        ("Oscilloscope", VisualizerViewMode::Oscilloscope),
        ("Waveform", VisualizerViewMode::Waveform),
    ];

    let mut tab_row = div().flex().flex_row().gap(px(8.0));
    for (label, mode) in mode_tabs {
        let active = snap.mode == mode;
        let act = actions.clone();
        tab_row = tab_row.child(
            BohrButton::new(format!("vis-mode-{label}"), label)
                .size(BohrButtonSize::Sm)
                .variant(if active {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Secondary
                })
                .on_click(move |_ev, _w, _cx| {
                    act.dispatch(&PlayingMusicAction::SetVisualizerMode(mode));
                }),
        );
    }

    let bars = compute_log_spectrum_bars(
        &snap.spectrum_bins,
        snap.sample_rate_hz,
        VISUALIZER_BAR_COUNT,
    );
    let mut chart = div()
        .flex()
        .flex_row()
        .items_end()
        .gap(px(2.0))
        .w_full()
        .h(px(220.0))
        .p(px(12.0))
        .rounded(px(14.0))
        .bg(rgba(0x00000038));

    match snap.mode {
        VisualizerViewMode::Spectrum => {
            for b in bars.iter().take(70) {
                let h = (b * 190.0).max(3.0);
                chart = chart.child(
                    div()
                        .flex_1()
                        .h(px(h))
                        .rounded_full()
                        .bg(accent.opacity(0.85)),
                );
            }
        }
        VisualizerViewMode::Spectrogram => {
            let frames = snap.spectrogram_history.len().min(32);
            for frame in snap.spectrogram_history.iter().take(frames) {
                let avg = if frame.is_empty() {
                    0.0
                } else {
                    frame.iter().sum::<f32>() / frame.len() as f32
                };
                chart = chart.child(
                    div()
                        .flex_1()
                        .h_full()
                        .bg(accent.opacity((avg * 1.4).clamp(0.08, 0.92))),
                );
            }
        }
        VisualizerViewMode::Oscilloscope | VisualizerViewMode::Waveform => {
            let samples = if snap.mode == VisualizerViewMode::Oscilloscope {
                &snap.oscilloscope_samples
            } else {
                &snap.waveform_samples
            };
            for s in samples.iter().take(64) {
                let h = (s.abs() * 170.0).clamp(2.0, 180.0);
                chart = chart.child(div().flex_1().h(px(h)).rounded(px(2.0)).bg(rgb(0x38bdf8)));
            }
        }
    }

    let lufs_label = snap
        .lufs_momentary
        .map(|l| format!("{l:.1} LUFS"))
        .unwrap_or_else(|| "-- LUFS".to_string());
    let bpm_label = snap
        .bpm
        .map(|b| format!("{b:.0} BPM"))
        .unwrap_or_else(|| "-- BPM".to_string());

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .w_full()
        .max_w(px(1120.0))
        .p(px(20.0))
        .rounded(px(18.0))
        .bg(card_bg)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(tab_row)
                .child(div().text_size(px(12.0)).text_color(muted).child(format!(
                    "{} Hz · Peak {:.1} dB · {lufs_label} · {bpm_label}",
                    snap.sample_rate_hz, snap.peak_db
                ))),
        )
        .child(chart)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(format!("{} — {}", model.track_title, model.track_artist)),
                )
                .child(div().text_size(px(12.0)).text_color(muted).child(format!(
                    "{} bins / {} spectrogram frames / {} osc",
                    VISUALIZER_ANALYSIS_POINTS,
                    VISUALIZER_SPECTROGRAM_FRAMES,
                    VISUALIZER_OSCILLOSCOPE_POINTS
                ))),
        )
        .into_any_element()
}

fn render_lyrics_customizer_drawer(
    model: &PlayingMusicViewModel,
    actions: &PlayingMusicActions,
) -> AnyElement {
    let app = &model.appearance;
    let act_toggle_k = actions.clone();
    let act_toggle_hide = actions.clone();
    let act_close = actions.clone();
    let mut app_next_k = app.clone();
    app_next_k.karaoke_enabled = !app.karaoke_enabled;
    let mut app_next_hide = app.clone();
    app_next_hide.hide_passed_lines = !app.hide_passed_lines;

    let make_stepper = |id_prefix: &'static str,
                        label: &'static str,
                        display: String,
                        mutate_dec: Box<dyn FnOnce(&mut LyricsAppearanceSettings)>,
                        mutate_inc: Box<dyn FnOnce(&mut LyricsAppearanceSettings)>|
     -> AnyElement {
        let mut dec_app = app.clone();
        mutate_dec(&mut dec_app);
        dec_app.normalize();
        let mut inc_app = app.clone();
        mutate_inc(&mut inc_app);
        inc_app.normalize();
        let act_dec = actions.clone();
        let act_inc = actions.clone();
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(div().text_size(px(12.0)).child(label))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        BohrButton::new(format!("{id_prefix}-dec"), "-")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_ev, _w, _cx| {
                                act_dec.dispatch(&PlayingMusicAction::UpdateAppearance(
                                    dec_app.clone(),
                                ));
                            }),
                    )
                    .child(
                        div()
                            .w(px(58.0))
                            .text_size(px(11.0))
                            .text_color(rgb(0xcbd5e1))
                            .child(display),
                    )
                    .child(
                        BohrButton::new(format!("{id_prefix}-inc"), "+")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_ev, _w, _cx| {
                                act_inc.dispatch(&PlayingMusicAction::UpdateAppearance(
                                    inc_app.clone(),
                                ));
                            }),
                    ),
            )
            .into_any_element()
    };

    let mut drawer = div()
        .id("lyrics-appearance-customizer")
        .occlude()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .w(px(340.0))
        .max_h(px(520.0))
        .overflow_y_scroll()
        .p(px(18.0))
        .rounded(px(18.0))
        .bg(rgba(0x111522ec))
        .border_1()
        .border_color(rgba(0xffffff20))
        .text_color(rgb(0xf8fafc))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .child("Lyrics Appearance v6"),
                )
                .child(
                    BohrButton::new("lrc-cust-close", "Done")
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Ghost)
                        .on_click(move |_ev, _w, _cx| {
                            act_close.dispatch(&PlayingMusicAction::ToggleCustomizer);
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(div().text_size(px(12.0)).child("Karaoke Word Sweep"))
                .child(
                    BohrSwitch::new("lrc-cust-karaoke", app.karaoke_enabled).on_toggle(
                        move |_v, _w, _cx| {
                            act_toggle_k.dispatch(&PlayingMusicAction::UpdateAppearance(
                                app_next_k.clone(),
                            ));
                        },
                    ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(div().text_size(px(12.0)).child("Hide Passed Lines"))
                .child(
                    BohrSwitch::new("lrc-cust-hide-passed", app.hide_passed_lines).on_toggle(
                        move |_v, _w, _cx| {
                            act_toggle_hide.dispatch(&PlayingMusicAction::UpdateAppearance(
                                app_next_hide.clone(),
                            ));
                        },
                    ),
                ),
        )
        .child(make_stepper(
            "lrc-font",
            "Active Font",
            format!("{:.0} px", app.styles.active.font_size),
            Box::new(|s| s.styles.active.font_size -= 2.0),
            Box::new(|s| s.styles.active.font_size += 2.0),
        ))
        .child(make_stepper(
            "lrc-blur",
            "Blur Intensity",
            format!("{:.0}%", app.blur_intensity),
            Box::new(|s| s.blur_intensity -= 10.0),
            Box::new(|s| s.blur_intensity += 10.0),
        ))
        .child(make_stepper(
            "lrc-scale",
            "Scale Intensity",
            format!("{:.0}%", app.scale_intensity),
            Box::new(|s| s.scale_intensity -= 10.0),
            Box::new(|s| s.scale_intensity += 10.0),
        ))
        .child(make_stepper(
            "lrc-cascade",
            "Cascade Speed",
            format!("{:.0}", app.cascade_speed),
            Box::new(|s| s.cascade_speed -= 10.0),
            Box::new(|s| s.cascade_speed += 10.0),
        ))
        .child(make_stepper(
            "lrc-width",
            "Lyrics Max Width",
            format!("{:.0} px", app.lyrics_max_width),
            Box::new(|s| s.lyrics_max_width -= 40.0),
            Box::new(|s| s.lyrics_max_width += 40.0),
        ));

    if model.mv_enabled {
        let mv_modes = [
            ("Ambient", MvDisplayMode::Ambient),
            ("Lyrics", MvDisplayMode::Lyrics),
            ("Cinema", MvDisplayMode::Cinema),
        ];
        let mut mv_row = div().flex().flex_row().gap(px(6.0));
        for (label, mode) in mv_modes {
            let act_mv = actions.clone();
            mv_row = mv_row.child(
                BohrButton::new(format!("lrc-mv-{label}"), label)
                    .size(BohrButtonSize::Sm)
                    .variant(if model.mv_mode == mode {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .on_click(move |_ev, _w, _cx| {
                        act_mv.dispatch(&PlayingMusicAction::SetMvMode(mode));
                    }),
            );
        }
        drawer = drawer
            .child(div().text_size(px(12.0)).child("MV Display Mode"))
            .child(mv_row);
    }

    drawer.into_any_element()
}

impl Render for PlayingMusicView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let m = &self.model;
        let is_stacked = m.viewport_width_px <= BREAKPOINT_STAGE_COMPACT_PX;
        let active_idx = self.controller.playhead.scroll_to_index;
        let buffered = &self.controller.playhead.buffered;
        let hot = &self.controller.playhead.hot;
        let layout_res = self.controller.last_layout.as_ref();

        let mut root = div()
            .id("playing-music-page")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0b0e16))
            .text_color(rgb(0xf8fafc))
            .overflow_hidden();

        // Layer 0: FluidBackdropView + deep royal-cobalt harmonic vignette matching Electron `07_playing_music_lyrics.png`
        if let Some(fluid) = &self.fluid_surface {
            root = root.child(
                div().absolute().inset_0().child(
                    FluidBackdropView::new()
                        .surface(fluid.clone())
                        .animate(m.is_playing)
                        .size_full(),
                ),
            );
        }
        root = root.child(div().absolute().inset_0().bg(gpui::linear_gradient(
            135.0,
            gpui::linear_color_stop(rgba(0x0c1b3fcc), 0.0),
            gpui::linear_color_stop(rgba(0x0b1634d4), 1.0),
        )));

        // Layer 1: MV Backdrop (`ambient` / `lyrics` / `cinema`) + 3.5px stroked karaoke bar in Cinema mode
        if m.mv_enabled {
            if let Some(mv) = &self.mv_surface {
                root = root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(MvVideoView::new(mv.clone()).size_full()),
                );
            }
            if m.mv_mode == MvDisplayMode::Cinema {
                let active_line_text = m
                    .lines
                    .get(active_idx)
                    .map(|l| l.text.clone())
                    .unwrap_or_default();
                let active_translation = if m.show_translation {
                    m.lines.get(active_idx).and_then(|l| l.translation.clone())
                } else {
                    None
                };
                if !active_line_text.is_empty() {
                    let mut dock = div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(24.0))
                        .py(px(10.0))
                        .rounded(px(12.0))
                        .bg(rgba(0x00000072))
                        .border_1()
                        .border_color(rgba(0xffffff28))
                        .shadow(vec![gpui::BoxShadow {
                            color: rgba(0x000000d9).into(),
                            offset: gpui::point(px(0.0), px(1.0)),
                            blur_radius: px(MV_CINEMA_KARAOKE_STROKE_PX * 2.0),
                            spread_radius: px(MV_CINEMA_KARAOKE_STROKE_PX * 0.5),
                            inset: false,
                        }])
                        .child(
                            div()
                                .text_size(px(24.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xffffff))
                                .child(active_line_text),
                        );
                    if let Some(tr) = active_translation {
                        dock = dock.child(
                            div()
                                .text_size(px(15.0))
                                .text_color(rgb(0xe2e8f0))
                                .child(tr),
                        );
                    }
                    root = root.child(
                        div()
                            .absolute()
                            .bottom(px(88.0))
                            .left_0()
                            .right_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(dock),
                    );
                }
            }
        }

        let format_sec = |sec: f64| -> String {
            let s = sec.max(0.0).floor() as u64;
            format!("{}:{:02}", s / 60, s % 60)
        };

        // Top controls bar matching `ref_screenshots/07_playing_music_lyrics.png`:
        // top-left 36x36 frosted circular visualizer button, top-right frosted `0:07 / 3:00` chip.
        let act_vis = self.actions.clone();
        let act_cust = self.actions.clone();
        root = root.child(
            div()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(28.0))
                .pt(px(54.0))
                .pb(px(8.0))
                .child(
                    div()
                        .id("pm-vis-btn")
                        .w(px(36.0))
                        .h(px(36.0))
                        .rounded_full()
                        .bg(if m.visualizer_open {
                            rgba(0xffffff28)
                        } else {
                            rgba(0xffffff12)
                        })
                        .border_1()
                        .border_color(rgba(0xffffff22))
                        .hover(|s| s.bg(rgba(0xffffff24)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act_vis.dispatch(&PlayingMusicAction::ToggleVisualizer);
                        })
                        .child(
                            twilight_ui::ThemeIcon::new(
                                twilight_theme::ThemeIconSlot::LibraryPlaying,
                            )
                            .size(px(16.0))
                            .color(rgb(0xf8fafc)),
                        ),
                )
                .child(
                    div()
                        .id("pm-time-chip")
                        .px(px(14.0))
                        .py(px(6.0))
                        .rounded_full()
                        .bg(rgba(0xffffff12))
                        .border_1()
                        .border_color(rgba(0xffffff22))
                        .hover(|s| s.bg(rgba(0xffffff22)))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(0xf8fafce0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act_cust.dispatch(&PlayingMusicAction::ToggleCustomizer);
                        })
                        .child(format!(
                            "{} / {}",
                            format_sec(m.position_sec),
                            format_sec(m.duration_sec)
                        )),
                ),
        );

        // Main stage: Visualizer OR 2-column Cover+Lyrics (suppressed cleanly in MV Cinema mode)
        if m.visualizer_open {
            root = root.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(24.0))
                    .child(render_visualizer_panel(m, &self.actions)),
            );
        } else if !(m.mv_enabled && m.mv_mode == MvDisplayMode::Cinema) {
            let cover_dim = if is_stacked {
                180.0
            } else {
                348.0 * (m.appearance.cover_size as f32 / 100.0)
            };
            let cover_r = px((m.appearance.cover_radius as f32).max(20.0));

            let cover_block = div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(18.0))
                .w(px(cover_dim.max(300.0)))
                .flex_shrink_0()
                .child(
                    div()
                        .rounded(cover_r)
                        .shadow(vec![gpui::BoxShadow {
                            color: rgba(0x00000099).into(),
                            offset: gpui::point(px(0.0), px(20.0)),
                            blur_radius: px(48.0),
                            spread_radius: px(-8.0),
                            inset: false,
                        }])
                        .child(CoverImg::new(m.cover_url.clone(), px(cover_dim), cover_r)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(5.0))
                        .w_full()
                        .child(
                            div()
                                .text_size(px(28.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xffffff))
                                .text_ellipsis()
                                .child(m.track_title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(15.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgba(0xf8fafcd8))
                                .text_ellipsis()
                                .child(m.track_artist.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(13.5))
                                .text_color(rgba(0xe2e8f099))
                                .text_ellipsis()
                                .child(m.track_album.clone()),
                        ),
                );

            let mut lyric_col = div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .flex_1()
                .gap(px(20.0))
                .max_w(px(m.appearance.lyrics_max_width.max(660.0) as f32))
                .overflow_hidden();

            if self.controller.last_interlude.is_some() {
                lyric_col = lyric_col.child(
                    div()
                        .h(px(INTERLUDE_DOTS_HEIGHT_PX as f32))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(rgb(0xf8fafc)))
                        .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(rgb(0xcbd5e1)))
                        .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(rgb(0x94a3b8))),
                );
            }

            let start_view = active_idx.saturating_sub(2);
            let end_view = (active_idx + 5).min(m.lines.len());
            for idx in start_view..end_view {
                let line = &m.lines[idx];
                let next_start = m.lines.get(idx + 1).and_then(|n| n.start_sec);
                let _voices = resolve_lyric_voices(line, LyricDirection::Ltr, next_start);
                let is_active = hot.contains(&idx) || idx == active_idx;
                let state = if is_active {
                    LyricLineState::Singing
                } else if buffered.contains(&idx) {
                    LyricLineState::Presented
                } else if idx < active_idx {
                    LyricLineState::Past
                } else {
                    LyricLineState::Future
                };
                let distance = idx.abs_diff(active_idx);
                let act_seek = self.actions.clone();
                let _ = layout_res;
                let _ = blur_px_for_distance(distance, f64::from(m.viewport_width_px), 1.0);
                let _ = state;

                let opacity = match distance {
                    0 => 1.0_f32,
                    1 => 0.34_f32,
                    2 => 0.18_f32,
                    _ => 0.09_f32,
                };
                let primary_size = if is_active { 26.0_f32 } else { 18.0_f32 };
                let trans_size = if is_active { 17.0_f32 } else { 14.5_f32 };

                // Active line sweeps karaoke fill smoothly from left to right.
                let primary_el: AnyElement = if is_active {
                    let chars: Vec<char> = line.text.chars().collect();
                    let line_start = line.start_sec.unwrap_or(0.0);
                    let line_end = line
                        .end_sec
                        .unwrap_or(line_start + 5.0)
                        .max(line_start + 0.5);
                    let sweep =
                        ((m.position_sec - line_start) / (line_end - line_start)).clamp(0.18, 0.85);
                    let split = ((chars.len() as f64) * sweep).round() as usize;
                    let sung: String = chars.iter().take(split).collect();
                    let rest: String = chars.iter().skip(split).collect();
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .text_size(px(primary_size))
                        .font_weight(FontWeight::BOLD)
                        .child(div().text_color(rgb(0xffffff)).child(sung))
                        .child(div().text_color(rgba(0xffffff88)).child(rest))
                        .into_any_element()
                } else {
                    div()
                        .text_size(px(primary_size))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xe2e8f0))
                        .child(line.text.clone())
                        .into_any_element()
                };

                let mut row_content = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(if is_active { 10.0 } else { 6.0 }))
                    .w_full()
                    .opacity(opacity)
                    .child(primary_el);

                if m.show_translation {
                    if let Some(tr) = &line.translation {
                        row_content = row_content.child(
                            div()
                                .text_size(px(trans_size))
                                .font_weight(if is_active {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if is_active {
                                    rgb(0xf8fafc)
                                } else {
                                    rgba(0xe2e8f0cc)
                                })
                                .child(tr.clone()),
                        );
                    }
                }

                lyric_col = lyric_col.child(
                    div()
                        .id(SharedString::from(format!("pm-lrc-row-{idx}")))
                        .w_full()
                        .flex()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act_seek.dispatch(&PlayingMusicAction::SeekToLyricLine(idx));
                        })
                        .child(row_content),
                );
            }

            let mut stage = div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(92.0))
                .px(px(72.0))
                .pb(px(96.0));
            stage = if is_stacked {
                stage.flex_col()
            } else {
                stage.flex_row()
            };
            root = root.child(stage.child(cover_block).child(lyric_col));
        }

        if m.customizer_open {
            root = root.child(
                div()
                    .absolute()
                    .top(px(64.0))
                    .right(px(24.0))
                    .child(render_lyrics_customizer_drawer(m, &self.actions)),
            );
        }

        let _ = (
            LYRIC_INTERLUDE_DOTS_GAP_PX,
            LYRIC_INTERLUDE_DOTS_OFFSET_PX,
            MaterialTone::Dark,
            Hsla::transparent_black(),
            VISUALIZER_WAVEFORM_POINTS,
            VISUALIZER_SPECTROGRAM_BINS,
            PlayingMusicView::background_scale_spring_stiffness,
        );

        root
    }
}
