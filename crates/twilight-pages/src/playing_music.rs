//! PlayingMusic AMLL stage, 3-mode MV backdrop + 3.5px karaoke dock, visualizer, and customizer.

use gpui::prelude::*;
use gpui::BorrowAppContext as _;
use gpui::{
    AnyElement, Context, FontWeight, Hsla, MouseButton, Render, Window, div, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use twilight_core::PlaybackOrderMode;
use twilight_gpu_fx::lyric_fx::{
    DEFAULT_WORD_FADE_WIDTH, EMPHASIS_FRAME_COUNT, EMPHASIS_MIN_DURATION_MS, KaraokeWordTiming,
    LYRIC_INTERLUDE_DOTS_GAP_PX, LYRIC_INTERLUDE_DOTS_OFFSET_PX, LyricAlignAnchor, LyricDirection,
    LyricLayoutLine, LyricLayoutOptions, LyricLayoutResult, LyricVoiceRole,
    build_emphasis_keyframes, build_karaoke_mask_plan, compute_emphasis_strength,
    compute_lyric_layout, resolve_cascade_speed_factor, should_emphasize_word,
};
use twilight_gpu_fx::lyric_spring::{
    LYRIC_BG_SCALE_SPRING, LYRIC_POS_Y_SPRING, LYRIC_SCALE_SPRING, LyricSpring,
};
use twilight_gpu_fx::{
    FluidBackdropState, FluidBackdropSurface, MaterialTone, MvDisplayMode, MvVideoSurface,
};
#[path = "playing_cinema.rs"] mod cinema;
#[path = "playing_movie_layers.rs"] mod movie_layers;
#[path = "playing_visualizer/mod.rs"]
mod instrument;
pub use instrument::Technical as VisualizerTechnical;
#[path = "singing_words.rs"]
mod singing_words;
#[path = "playing_interlude.rs"] mod interlude;
pub use interlude::InterludeSample;
#[path = "playing_lyric_viewport.rs"]
mod lyric_viewport;
#[path = "playing_lyric_css.rs"]
mod lyric_css;
#[path = "playing_lyric_mask.rs"]
mod lyric_mask;
#[path="playing_movie_dock.rs"]
mod movie_dock;
#[path = "playing_stage.rs"]
pub mod stage;
#[path = "playing_css.rs"]
mod css;
#[path = "playing_apple/mod.rs"]
mod apple;
pub use apple::DriftLoader;
use twilight_theme::ThemeMode;
use twilight_ui::{
    FluidBackdropView, LyricFxLineSurface,
};

/// Shared page and editor preview renderer; colors are composed over the actual panel.
pub fn lyric_styled_label(
    id: String,
    text: &str,
    style: &LyricsTextStyle,
    ink: Hsla,
    active: bool,
) -> AnyElement {
    if style.color_mode == LyricsColorMode::Theme {
        let mut preview = style.clone();
        preview.opacity = 100.;
        lyric_viewport::styled_label(
            id,
            text,
            &preview,
            1.,
            ink.opacity((style.opacity.max(22.) / 100.) as f32),
            active,
        )
        .into_any_element()
    } else {
        lyric_viewport::styled_label(id, text, style, 1., ink, active).into_any_element()
    }
}

/// Customizer stage line sung with the page's karaoke renderer. Like the page,
/// the current lead line keeps theme ink; `karaoke` mirrors the page's sweep ink.
pub fn lyric_singing_label(
    id: String,
    text: &str,
    words: Arc<[LyricWordItem]>,
    style: &LyricsTextStyle,
    appearance: &LyricsAppearanceSettings,
    now: f64,
) -> AnyElement {
    let mut lead = style.clone();
    lead.color_mode = LyricsColorMode::Theme;
    let karaoke = if appearance.color_mode == LyricsColorMode::Custom {
        appearance
            .karaoke_color
            .strip_prefix('#')
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .map_or(Hsla::white(), |v| rgb(v).into())
    } else {
        Hsla::white()
    };
    lyric_viewport::singing_label(id, text, words, &lead, karaoke, appearance.karaoke_enabled, now)
        .into_any_element()
}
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

mod focus_count_serde {
    use super::LyricsFocusLineCount as Count;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(value: &Count, s: S) -> Result<S::Ok, S::Error> {
        match value {
            Count::All => "all".serialize(s),
            Count::One => 1u8.serialize(s),
            Count::Three => 3u8.serialize(s),
            Count::Five => 5u8.serialize(s),
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Count, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Number(u8),
            Old(Count),
        }
        Ok(match Wire::deserialize(d)? {
            Wire::Old(c) => c,
            Wire::Number(1) => Count::One,
            Wire::Number(3) => Count::Three,
            Wire::Number(5) => Count::Five,
            Wire::Number(_) => Count::All,
        })
    }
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
    #[serde(rename = "fontStyle", alias = "italic", with = "font_style_serde")]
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

mod font_style_serde {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(italic: &bool, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(if *italic { "italic" } else { "normal" })
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Style {
            Name(String),
            Legacy(bool),
        }
        Ok(match Style::deserialize(d)? {
            Style::Name(s) => s == "italic",
            Style::Legacy(v) => v,
        })
    }
}

impl Default for LyricsTextStyle {
    fn default() -> Self {
        Self {
            font_family: LyricsFontFamily::Inherit,
            custom_font_family: String::new(),
            font_size: 30.0,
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
                font_size: 22.0,
                font_weight: 500,
                line_height: 1.3,
                opacity: 62.0,
                highlight_intensity: 20.0,
                ..LyricsTextStyle::default()
            },
            translation: LyricsTextStyle {
                font_size: 22.0,
                font_weight: 500,
                line_height: 1.3,
                opacity: 82.0,
                highlight_intensity: 24.0,
                ..LyricsTextStyle::default()
            },
            romanization: LyricsTextStyle {
                font_size: 20.0,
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
    /// TTML lays voice lanes out physically; a stored right alignment is displayed
    /// centered for that format, without changing the profile for other songs.
    pub fn for_format(&self, ttml: bool) -> std::borrow::Cow<'_, Self> {
        if !ttml
            || !ALL_LYRICS_STYLE_TARGETS
                .iter()
                .any(|&t| self.get(t).align == LyricsAlign::Right)
        {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut copy = self.clone();
        for &t in ALL_LYRICS_STYLE_TARGETS {
            if copy.get(t).align == LyricsAlign::Right {
                copy.get_mut(t).align = LyricsAlign::Center
            }
        }
        std::borrow::Cow::Owned(copy)
    }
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
    #[serde(with = "focus_count_serde")]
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
            font_size: 30.0,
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
    /// First run uses the 30px lyric / 22px translation defaults; explicit
    /// stored v6 layer sizes always win.
    pub fn from_stored(raw: Option<&serde_json::Value>) -> Self {
        let mut value = raw
            .cloned()
            .and_then(|v| serde_json::from_value::<Self>(v).ok())
            .unwrap_or_default();
        value.normalize();
        value
    }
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
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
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
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub translation_words:Vec<LyricWordItem>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub romanization_words:Vec<LyricWordItem>,
}

/// Single parsed lyric row in `PlayingMusic`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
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

/// In the renderer, ordinary LRC lines can have timestamps without word-by-word motion.
fn is_non_dynamic_timeline(lines: &[LyricLineModel]) -> bool {
    lines.iter().all(|line|line.words.len()<=1 && line.voices.iter().all(|voice|voice.words.len()<=1))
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
        vec![LyricVoiceLayerModel {translation_words:vec![],romanization_words:vec![],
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
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(default,rename_all="camelCase")]
pub struct MovieControls {
    pub available:bool,pub enabled:bool,pub active_track:bool,pub preferred_source:String,
    pub provider_id:String,pub preferred_quality:String,pub quality_badge:String,pub offset:f64,
}
impl Default for MovieControls{
    fn default()->Self{Self{available:false,enabled:false,active_track:false,preferred_source:"bili".into(),provider_id:String::new(),preferred_quality:"auto".into(),quality_badge:String::new(),offset:0.}}
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayingMusicViewModel {
    pub theme_mode: ThemeMode,
    pub track_title: String,
    pub track_artist: String,
    pub track_album: String,
    pub cover_url: Option<String>,
    pub quality_badge: String,
    pub source_badge: Option<String>,
    #[serde(default)]
    pub lyric_offset_seconds: f64,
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
    #[serde(default)]
    pub movie:MovieControls,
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
            lyric_offset_seconds: 0.,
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
            movie:Default::default(),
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
    OpenSourcePlaylist,
    OpenArtist(String),
    OpenAlbum,
    OpenPlayerAppearance,
    TogglePlayPause,
    PreviousTrack,
    NextTrack,
    SeekSeconds(f64),
    ToggleVisualizer,
    SetVisualizerMode(VisualizerViewMode),
    ToggleCustomizer,
    /// The first-run pointer at the lyric customizer was acknowledged.
    DismissLyricHint,
    UpdateAppearance(LyricsAppearanceSettings),
    SetMvMode(MvDisplayMode),
    ToggleMvOriginalAudio,
    ToggleMovieEnabled,
    CycleMovieSource,
    CycleMovieQuality,
    AdjustMovieOffset(f64),
    ResetMovieOffset,
    SeekToLyricLine(usize),
    ToggleFavorite,
    SetVolume(f64),
    ToggleMute,
    ToggleTranslation,
    ToggleRomanization,
    SetLayout(twilight_core::NowPlayingLayout),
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

// A wheel event freezes the layout's clock, not its estimates of wrapped row heights.
struct BrowseLayout {
    input: u64,
    revision: u64,
    playhead: LyricPlayheadState,
    interlude: Option<LyricInterlude>,
}

/// Interactive AMLL springs + layout controller maintained per-line for smooth 60–240Hz ticks.
#[derive(Default)]
pub struct PlayingMusicStageController {
    pub playhead: LyricPlayheadState,
    pub springs_pos_y: Vec<LyricSpring>,
    pub springs_scale: Vec<LyricSpring>,
    pub last_layout: Option<LyricLayoutResult>,
    pub last_interlude: Option<LyricInterlude>,
    browse_layout: Option<BrowseLayout>,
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
        self.tick_at(model, &timeline, dt_seconds, is_seek, is_seek, &Default::default())
    }

    fn tick_at(
        &mut self,
        model: &PlayingMusicViewModel,
        timeline: &[LyricTimelineEntry],
        dt_seconds: f64,
        is_seek: bool,
        snap_layout: bool,
        viewport: &lyric_viewport::Viewport,
    ) -> &LyricLayoutResult {
        self.tick_layout(model, timeline, dt_seconds, is_seek, snap_layout, viewport, false)
    }

    fn tick_layout(
        &mut self,
        model: &PlayingMusicViewModel,
        timeline: &[LyricTimelineEntry],
        dt_seconds: f64,
        is_seek: bool,
        snap_layout: bool,
        viewport: &lyric_viewport::Viewport,
        clock_only: bool,
    ) -> &LyricLayoutResult {
        let position = model.position_sec + model.lyric_offset_seconds;
        let (next_ph, _) = advance_lyric_playhead(
            timeline,
            &self.playhead,
            position,
            is_seek,
        );
        let interlude = find_lyric_interlude(timeline, &next_ph, position);
        let targets_unchanged = clock_only
            && self.playhead == next_ph
            && self.last_interlude.map(|dots| dots.after_index)
                == interlude.map(|dots| dots.after_index);
        self.playhead = next_ph;
        self.last_interlude = interlude;
        let locked_browse = viewport.browsing() && self.browse_layout.as_ref().is_some_and(|b| {
            b.input == viewport.browse_revision && b.revision == viewport.revision
        });
        if (targets_unchanged || locked_browse) && self.last_layout.is_some() {
            self.advance_springs(dt_seconds);
            return self.last_layout.as_ref().expect("checked above");
        }
        if !viewport.browsing() {
            self.browse_layout = None;
        } else if self.browse_layout.as_ref().is_none_or(|b| b.input != viewport.browse_revision) {
            self.browse_layout = Some(BrowseLayout {
                input: viewport.browse_revision,
                revision: viewport.revision,
                playhead: self.playhead.clone(),
                interlude,
            });
        }
        let (layout_head, layout_interlude) = match &mut self.browse_layout {
            Some(browse) => {
                browse.revision = viewport.revision;
                (&browse.playhead, browse.interlude)
            }
            None => (&self.playhead, interlude),
        };

        let line_items: Vec<LyricLayoutLine> = model
            .lines
            .iter()
            .enumerate()
            .map(|(index, line)| LyricLayoutLine {
                index,
                height: viewport.line_height(
                    index,
                    line,
                    model,
                    layout_head.hot.contains(&index),
                ),
                is_background: !line.voices.is_empty()
                    && line
                        .voices
                        .iter()
                        .all(|v| v.role == LyricVoiceRole::Background),
            })
            .collect();

        let hot: HashSet<usize> = layout_head.hot.iter().copied().collect();
        let buffered: HashSet<usize> = layout_head.buffered.iter().copied().collect();
        let focus_set = build_focus_window_set(
            &model.appearance.focus_line_count,
            layout_head.scroll_to_index,
            model.lines.len(),
        );

        let mut opts = LyricLayoutOptions::defaults(
            &line_items,
            &buffered,
            viewport
                .height
                .unwrap_or(f64::from(model.viewport_height_px)),
        );
        opts.hot = Some(&hot);
        // The original viewport uses row zero when the plain-text source has no
        // active timestamp; the timeline's seek fallback points at the last row.
        opts.scroll_to_index = if timeline.iter().any(|line| line.timed) { layout_head.scroll_to_index } else { 0 };
        opts.viewport_width = viewport.width.unwrap_or(f64::from(model.viewport_width_px));
        opts.scroll_offset = viewport.offset;
        opts.bottom_reserved_px = viewport.bar_height;
        opts.is_non_dynamic = is_non_dynamic_timeline(&model.lines);
        opts.inactive_dim = if model.appearance.inactive_opacity == 100.0 {
            0.66
        } else {
            model.appearance.inactive_opacity / 100.0
        };
        opts.align_position = model.appearance.anchor_position;
        opts.align_anchor = LyricAlignAnchor::Center;
        opts.is_playing = model.is_playing;
        opts.is_seeking = snap_layout || viewport.browsing();
        opts.hide_passed_lines = model.appearance.hide_passed_lines;
        opts.scale_intensity = model.appearance.scale_intensity / 100.0;
        opts.blur_intensity = model.appearance.blur_intensity / 100.0;
        opts.cascade_speed_factor = resolve_cascade_speed_factor(model.appearance.cascade_speed);
        opts.focus_window = if viewport.browsing() { None } else { focus_set.as_ref() };
        if let Some(interlude) = layout_interlude {
            opts.interlude_after_index = Some(interlude.after_index);
            opts.interlude_dots_height = INTERLUDE_DOTS_HEIGHT_PX;
        }

        let result = compute_lyric_layout(&opts);
        self.sync_springs(&result, dt_seconds, snap_layout);
        self.last_layout = Some(result);
        self.last_layout.as_ref().expect("just set")
    }

    fn sync_springs(&mut self, layout: &LyricLayoutResult, dt_seconds: f64, snap: bool) {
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
            if snap {
                self.springs_pos_y[i].set_position(target.top);
                self.springs_scale[i].set_position(target.scale);
                continue;
            }
            self.springs_pos_y[i].set_target_position(target.top, target.delay);
            self.springs_pos_y[i].update(dt_seconds);
            self.springs_scale[i].set_target_position(target.scale, 0.);
            self.springs_scale[i].update(dt_seconds);
        }
    }
    fn advance_springs(&mut self, dt_seconds: f64) {
        for spring in self.springs_pos_y.iter_mut().chain(&mut self.springs_scale) {
            if !spring.arrived() { spring.update(dt_seconds); }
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
struct PlaylistOriginTip;
impl Render for PlaylistOriginTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().px_3().py_1().rounded_md().bg(rgba(0x202126f5))
            .text_color(Hsla::white()).text_size(px(13.))
            .child(twilight_ui::l(twilight_ui::ActiveLocaleState::current(cx), "返回来源歌单", "Go to source playlist"))
    }
}

fn origin_icon(size: f32, color: Hsla) -> AnyElement {
    twilight_ui::icons::ThemeIcon::new(twilight_theme::ThemeIconSlot::LibraryPlaylist)
        .size(px(size)).color(color).into_any_element()
}

pub struct PlayingMusicView {
    pub model: PlayingMusicViewModel,
    pub actions: PlayingMusicActions,
    pub controller: PlayingMusicStageController,
    pub fluid_surface: Option<Arc<FluidBackdropSurface>>,
    pub stage: stage::PlayingStage,
    pub movie_animating:bool,
    movie_pill_hover:bool,
    movie_exit_hover:bool,
    context_menu: Option<(gpui::Point<gpui::Pixels>, Option<String>)>,
    metadata_selection: std::rc::Rc<std::cell::RefCell<crate::home_text::selection::Document>>,
    viewport: lyric_viewport::Viewport,
    instrument: instrument::Instrument,
    cinema:cinema::Cinema,
    cinema_dock:cinema::Dock,
    cinema_media:cinema::Media,
    switch:instrument::handoff::Switch,
    #[cfg(windows)]
    switch_cache:twilight_gpu_fx::stage_handoff::HandoffCache,
    timeline: Vec<LyricTimelineEntry>,
    pub mv_surface: Option<Arc<MvVideoSurface>>,
    pub lyric_surfaces: Vec<Arc<LyricFxLineSurface>>,
    pub lyric_hint: LyricHint,
    hud: HudIdle,
    apple: apple::ApplePage,
}

/// The stage buttons fade out while the pointer rests, so the page settles
/// on cover and lyrics. Any pointer movement in the window brings them back.
#[derive(Default)]
struct HudIdle {
    active: Option<std::time::Instant>,
    pointer: Option<gpui::Point<gpui::Pixels>>,
    shown: bool,
    from: f32,
    since: Option<std::time::Instant>,
    wake: Option<gpui::Task<()>>,
}

impl HudIdle {
    const IDLE: std::time::Duration = std::time::Duration::from_millis(2500);

    fn value(&self, now: std::time::Instant, still: bool) -> (f32, bool) {
        let target = if self.shown { 1. } else { 0. };
        let Some(since) = self.since.filter(|_| !still) else { return (target, false) };
        let span = if self.shown { 0.18 } else { 0.45 };
        let t = (now.duration_since(since).as_secs_f32() / span).min(1.);
        let e = if self.shown { 1. - (1. - t).powi(3) } else { t * t * (3. - 2. * t) };
        (self.from + (target - self.from) * e, t < 1.)
    }

    fn retarget(&mut self, shown: bool, now: std::time::Instant, still: bool) {
        if shown != self.shown {
            self.from = self.value(now, still).0;
            self.shown = shown;
            self.since = Some(now);
        }
    }
}

/// First-run pointer at the lyric customizer. `pending` is projected from the
/// persisted flag; the timestamps only drive this session's entrance and exit.
#[derive(Default)]
pub struct LyricHint {
    pub pending: bool,
    reveal_at: Option<Instant>,
    hidden_at: Option<Instant>,
    wake: Option<(Instant, gpui::Task<()>)>,
}

#[derive(Default)]
struct HintFrame {
    // Seconds since reveal and normalized exit progress.
    bubble: Option<(f32, f32)>,
    animate: bool,
    wake_at: Option<Instant>,
}

impl LyricHint {
    const DELAY: Duration = Duration::from_millis(1400);
    const LIFE: Duration = Duration::from_secs(18);
    const OUT: Duration = Duration::from_millis(280);
    const PULSE: Duration = Duration::from_millis(1350);

    fn leave(&mut self, now: Instant) {
        self.wake = None;
        // Visiting another page before the reveal shouldn't consume the intro.
        if self.reveal_at.is_some_and(|at| now < at) {
            self.reveal_at = None;
        }
    }

    fn frame(&mut self, now: Instant, wanted: bool, still: bool) -> HintFrame {
        if self.reveal_at.is_none() && wanted {
            self.reveal_at = Some(now + Self::DELAY);
        }
        let Some(reveal) = self.reveal_at else { return HintFrame::default() };
        let Some(age) = now.checked_duration_since(reveal) else {
            if !wanted {
                self.reveal_at = None;
                return HintFrame::default();
            }
            return HintFrame { wake_at: Some(reveal), ..Default::default() };
        };
        let expires = reveal + Self::LIFE;
        if !wanted || now >= expires {
            self.hidden_at.get_or_insert(now.min(expires));
        }
        let mut out = 0.;
        if let Some(hidden) = self.hidden_at {
            let elapsed = now.duration_since(hidden);
            if still || elapsed >= Self::OUT {
                return HintFrame::default();
            }
            out = elapsed.as_secs_f32() / Self::OUT.as_secs_f32();
        }
        let animate = !still && (age < Self::PULSE * 2 || self.hidden_at.is_some());
        HintFrame {
            bubble: Some((age.as_secs_f32(), out)),
            animate,
            wake_at: (!animate).then_some(expires),
        }
    }

    fn schedule(&mut self, at: Option<Instant>, cx: &mut Context<PlayingMusicView>) {
        if self.wake.as_ref().map(|(deadline, _)| *deadline) == at {
            return;
        }
        self.wake = at.map(|deadline| {
            let task = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(deadline.saturating_duration_since(Instant::now())).await;
                let _ = this.update(cx, |view, cx| {
                    view.lyric_hint.wake = None;
                    cx.notify();
                });
            });
            (deadline, task)
        });
    }
}

impl PlayingMusicView {
    pub fn new(model: PlayingMusicViewModel, actions: PlayingMusicActions) -> Self {
        let mut view = Self {
            model,
            actions,
            controller: PlayingMusicStageController::default(),
            stage: Default::default(),
            movie_animating:false,movie_pill_hover:false,movie_exit_hover:false,context_menu: None,
            metadata_selection: Default::default(),
            viewport: Default::default(),
            instrument: Default::default(),
            cinema:Default::default(),cinema_dock:Default::default(),cinema_media:Default::default(),switch:Default::default(),
            #[cfg(windows)]
            switch_cache:Default::default(),
            timeline: Vec::new(),
            fluid_surface: Some(Arc::new(FluidBackdropSurface::new(
                FluidBackdropState::default(),
            ))),
            mv_surface: None,
            lyric_surfaces: Vec::new(),
            lyric_hint: LyricHint::default(),
            hud: HudIdle::default(),
            apple: Default::default(),
        };
        view.lyrics_changed();
        view
    }

    pub fn instrument_occurrence(&self)->Option<&str>{self.instrument.occurrence.as_deref()}
    pub fn bind_instrument(&mut self,id:Option<&str>,tech:VisualizerTechnical){self.instrument.occurrence=id.map(str::to_owned);self.instrument.technical=tech;self.instrument.stop();}
    pub fn instrument_metadata(&self) -> &VisualizerTechnical { &self.instrument.technical }
    pub fn set_instrument_metadata(&mut self,v:VisualizerTechnical){self.instrument.technical=v;}
    pub fn instrument_visible(&self)->bool{self.model.visualizer_open&&self.switch.displayed}
    pub fn leave_playing_page(&mut self){
        self.lyric_hint.leave(Instant::now());
        self.model.visualizer_open=false;self.hud=HudIdle::default();self.switch=Default::default();self.cinema=Default::default();self.cinema_dock=Default::default();self.cinema_media=Default::default();self.instrument.stop();self.apple.rest();
    }
    pub fn instrument_raw_levels(&self)->(Option<f32>,Option<f32>,Option<f32>){self.instrument.raw_levels()}
    pub fn instrument_readout(&self)->(Option<f64>,&'static str,Option<f32>,Option<f32>){self.instrument.readout()}
    pub fn instrument_control(&mut self){self.instrument.control()}
    pub fn pause_instrument(&mut self){self.instrument.pause();}
    pub fn stop_instrument(&mut self){self.instrument.stop();}
    pub fn instrument_signal(&mut self,rate:u32,bars:&[f64],wave:&[f64],peak:f64,rms:f64,lufs:Option<f64>){self.instrument.ingest(rate,bars,wave,peak,rms,lufs)}
    pub fn instrument_active(&self)->bool{self.instrument.has_signal()}
    pub fn preview_seek(&mut self, position: f64) {
        if self.model.visualizer_open {
            self.instrument.control();
        }
        self.model.position_sec = position;
        self.viewport.snap = true;
    }

    pub fn update_model(&mut self, model: PlayingMusicViewModel, is_seek: bool) {
        if self.model.visualizer_open && (is_seek || (self.model.position_sec-model.position_sec).abs()>3.) {self.instrument.control();}
        let changed = self.model.lines != model.lines;
        if model.appearance != self.model.appearance {
            self.viewport.invalidate();
            self.apple.remeasure();
        }
        self.model = model;
        if changed {
            self.lyrics_changed()
        } else {
            self.viewport.snap |= is_seek;
        }
    }
    pub fn lyrics_changed(&mut self) {
        self.timeline = build_lyric_timeline(&self.model.lines);
        self.apple.load_lyrics(&self.model.lines, &self.timeline);
        self.viewport.invalidate();
        self.viewport.clock.reset();
        self.viewport.offset = 0.;
        self.viewport.browse_until = None;
        self.controller.playhead = Default::default();
        self.controller
            .tick_at(&self.model, &self.timeline, 0., true, true, &self.viewport);
    }
    pub fn dismiss_stage_menu(&mut self)->bool{self.context_menu.take().is_some()||self.apple.close_popover()}
    pub fn set_bar_reserve(&mut self, height: f32, see_through: bool) {
        self.viewport.bar_height = f64::from(height);
        self.viewport.bar_see_through = see_through;
    }
    pub fn set_lyric_appearance(&mut self, value: LyricsAppearanceSettings) {
        if self.model.appearance != value {
            self.model.appearance = value;
            self.viewport.invalidate();
            self.apple.remeasure();
        }
    }
    /// Which extra text the lyrics carry under each line.
    pub fn show_lyric_layers(&mut self, translation: bool, romanization: bool) {
        let m = &mut self.model;
        if (m.show_translation, m.show_romanization) != (translation, romanization) {
            (m.show_translation, m.show_romanization) = (translation, romanization);
            self.viewport.invalidate();
            self.apple.remeasure();
        }
    }

    /// Ensures reusable `LYRIC_BG_SCALE_SPRING` parameter constants stay anchored cleanly.
    pub fn background_scale_spring_stiffness() -> f64 {
        LYRIC_BG_SCALE_SPRING.stiffness
    }
}

impl PlayingMusicView {
    /// One-time bubble under the "Aa" button saying where lyric styling lives.
    /// It waits for the page to settle, pulses twice, and leaves by itself.
    fn lyric_hint_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = &self.model;
        let wanted = self.lyric_hint.pending
            && !m.visualizer_open
            && !m.customizer_open
            && !(m.mv_enabled && m.mv_mode == MvDisplayMode::Cinema);
        let still = cx.reduce_motion() || self.stage.motion_off;
        let hint = &mut self.lyric_hint;
        let frame = hint.frame(Instant::now(), wanted, still);
        hint.schedule(frame.wake_at, cx);
        let (t, out) = frame.bubble?;
        if frame.animate {
            window.request_animation_frame();
        }
        let ease = |t: f32| { let t = t.clamp(0., 1.); 1. - (1. - t).powi(4) };
        let pop = |t: f32| {
            let t = t.clamp(0., 1.);
            1. + 2.70158 * (t - 1.).powi(3) + 1.70158 * (t - 1.).powi(2)
        };
        let (enter, rise) = if still { (1., 1.) } else { (ease(t / 0.42), pop(t / 0.56)) };
        let leave = if still { 0. } else { ease(out) };
        let alpha = enter * (1. - leave);
        let lift = (1. - rise) * 10. - leave * 6.;
        // Two soft rings radiate from the button, then the bubble just waits.
        let rings = if still { 0. } else { t / LyricHint::PULSE.as_secs_f32() };
        let mut layer = div().absolute().inset_0().size_full();
        if rings < 2. && hint.hidden_at.is_none() {
            let r = rings.fract();
            let size = 40. + 30. * ease(r);
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(112. - size / 2.))
                    .top(px(76. - size / 2.))
                    .size(px(size))
                    .rounded_full()
                    .border_2()
                    .border_color(Hsla::white().opacity(0.55 * (1. - r) * alpha)),
            );
        }
        let dismiss = cx.listener(|v, _: &gpui::ClickEvent, _, cx| {
            v.lyric_hint.hidden_at.get_or_insert_with(Instant::now);
            v.actions.dispatch(&PlayingMusicAction::DismissLyricHint);
            cx.notify();
        });
        let open = cx.listener(|v, _: &gpui::ClickEvent, _, cx| {
            v.lyric_hint.hidden_at.get_or_insert_with(Instant::now);
            v.actions.dispatch(&PlayingMusicAction::ToggleCustomizer);
            cx.notify();
        });
        let ink = rgb(0x10131a);
        let arrow = gpui::canvas(
            |_, _, _| {},
            |b, _, w, _| {
                let o = b.origin;
                let mut pb = gpui::PathBuilder::fill();
                pb.add_polygon(
                    &[
                        o + gpui::point(px(0.), b.size.height),
                        o + gpui::point(b.size.width / 2., px(0.)),
                        o + gpui::point(b.size.width, b.size.height),
                    ],
                    true,
                );
                if let Ok(path) = pb.build() {
                    w.paint_path(path, Hsla::white());
                }
            },
        )
        .absolute()
        .left(px(26.))
        .top(px(-7.))
        .w(px(16.))
        .h(px(8.));
        let bubble = div()
            .id("pm-lyric-hint")
            .absolute()
            .left(px(78.))
            .top(px(112. + lift))
            .w(px(264.))
            .opacity(alpha)
            .occlude()
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(arrow)
            .child(
                div()
                    .w_full()
                    .rounded(px(18.))
                    .bg(Hsla::white())
                    .shadow(vec![gpui::BoxShadow {
                        color: Hsla::black().opacity(0.28),
                        offset: gpui::point(px(0.), px(14.)),
                        blur_radius: px(36.),
                        spread_radius: px(-6.),
                        inset: false,
                    }])
                    .px(px(18.))
                    .pt(px(16.))
                    .pb(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().size(px(8.)).rounded_full().bg(rgb(self.stage.fallback_color)))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .line_height(px(22.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child("歌词，也可以换个样子"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(19.))
                            .text_color(rgb(0x5d6373))
                            .child("字体、字号、颜色和动效都在这里调整，改动会立刻出现在歌词上。"),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(6.))
                            .child(
                                div()
                                    .id("pm-lyric-hint-dismiss")
                                    .role(gpui::Role::Button)
                                    .cursor_pointer()
                                    .px(px(12.))
                                    .h(px(30.))
                                    .flex()
                                    .items_center()
                                    .rounded_full()
                                    .text_size(px(12.5))
                                    .text_color(rgb(0x5d6373))
                                    .hover(|s| s.bg(rgba(0x10131a0d)))
                                    .on_click(dismiss)
                                    .child("知道了"),
                            )
                            .child(
                                div()
                                    .id("pm-lyric-hint-open")
                                    .role(gpui::Role::Button)
                                    .cursor_pointer()
                                    .px(px(14.))
                                    .h(px(30.))
                                    .flex()
                                    .items_center()
                                    .rounded_full()
                                    .bg(ink)
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Hsla::white())
                                    .hover(|s| s.bg(rgb(0x2a2f3b)))
                                    .on_click(open)
                                    .child("现在试试"),
                            ),
                    ),
            );
        Some(layer.child(bubble).into_any_element())
    }
    fn hud_stir(&mut self, at: Option<gpui::Point<gpui::Pixels>>, cx: &mut Context<Self>) {
        let hud = &mut self.hud;
        // Windows can repeat a move at the same point; only real motion counts.
        if let Some(p) = at && hud.pointer.replace(p) == Some(p) {
            return;
        }
        hud.active = Some(std::time::Instant::now());
        if !hud.shown {
            cx.notify();
        }
        if hud.wake.is_none() {
            hud.wake = Some(Self::hud_wake(HudIdle::IDLE, cx));
        }
    }

    fn hud_wake(after: std::time::Duration, cx: &mut Context<Self>) -> gpui::Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let _ = this.update(cx, |v, cx| {
                v.hud.wake = None;
                cx.notify();
            });
        })
    }

    /// Watches pointer activity anywhere in the window, including over the
    /// player bar and other occluding layers, without taking part in hit tests.
    fn hud_watch(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        gpui::canvas(|_, _, _| {}, move |_, _, window, _| {
            let moved = this.clone();
            window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    let _ = moved.update(cx, |v, cx| v.hud_stir(Some(e.position), cx));
                }
            });
            let pressed = this.clone();
            window.on_mouse_event(move |_: &gpui::MouseDownEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    let _ = pressed.update(cx, |v, cx| v.hud_stir(None, cx));
                }
            });
        })
        .absolute()
        .size_0()
    }

    fn hud_alpha(&mut self, hold: bool, window: &mut Window, cx: &mut Context<Self>) -> f32 {
        let now = std::time::Instant::now();
        let still = cx.reduce_motion() || self.stage.motion_off;
        // Resting on the buttons keeps them up; leaving produces motion again.
        let p = window.mouse_position();
        let over = window.is_window_hovered()
            && (34. ..190.).contains(&p.x.as_f32())
            && (48. ..104.).contains(&p.y.as_f32());
        let hud = &mut self.hud;
        let idle = now.duration_since(*hud.active.get_or_insert(now));
        let shown = hold || over || idle < HudIdle::IDLE;
        hud.retarget(shown, now, still);
        let (alpha, moving) = hud.value(now, still);
        if moving {
            window.request_animation_frame();
        }
        if shown && !hold && !over && hud.wake.is_none() {
            let left = HudIdle::IDLE.saturating_sub(idle) + std::time::Duration::from_millis(16);
            hud.wake = Some(Self::hud_wake(left, cx));
        }
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
            cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|audit, _| {
                audit.values.insert(
                    "pm-stage-hud".into(),
                    serde_json::json!({"shown": shown, "alpha": alpha, "hold": hold, "over": over}).to_string(),
                );
            });
        }
        alpha
    }

    fn stage_hud(&self,alpha:f32,cx:&Context<Self>)->gpui::Div{
        let m=&self.model;
        // The HUD is drawn over the same custom page as the credits, except
        // when video or the visualizer supplies its own dark instrument surface.
        let custom=self.stage.page_background_ink.filter(|_|!m.visualizer_open&&!m.mv_enabled);
        let token=|key:&str,fallback:Hsla|twilight_ui::ActiveThemeState::try_global(cx).map_or(fallback,|theme|theme.playback_theme().tokens.color(key));
        let label=custom.map_or_else(||token("playback.control.text",Hsla::white().opacity(0.7)),|(text,_)|text);
        let surface=custom.map_or_else(||token("playback.control.surface",Hsla::white().opacity(0.08)),|(text,_)|text.opacity(0.08));
        let border=custom.map_or_else(||token("playback.control.border",Hsla::white().opacity(0.1)),|(text,_)|text.opacity(0.1));
        let hover=custom.map_or_else(||token("playback.control.hoverSurface",Hsla::white().opacity(0.14)),|(text,_)|text.opacity(0.14));
        let hover_border=custom.map_or_else(||token("playback.control.hoverBorder",Hsla::white().opacity(0.16)),|(text,_)|text.opacity(0.16));

        // Top controls bar matching `ref_screenshots/07_playing_music_lyrics.png`:
        // top-left 40x40 frosted circular visualizer button. Playback time lives in the player bar.
        let act_vis = self.actions.clone();

        div()
            .absolute()
            .inset_0()
            .size_full()
            .when(alpha < 1., |d| d.opacity(alpha))
            .when(self.stage.playlist_origin.is_some() && !m.customizer_open && !m.visualizer_open, |d| {
                let actions = self.actions.clone();
                let locale = twilight_ui::ActiveLocaleState::current(cx);
                d.child(css::control(div()
                    .id("pm-source-playlist").absolute().right(px(42.)).top(px(56.))
                    .child(instrument::marker("pm-source-playlist"))
                    .h(px(40.)).px_3().gap_1().rounded_full()
                    .role(gpui::Role::Button).aria_label(twilight_ui::l(locale, "返回来源歌单", "Go to source playlist"))
                    .focusable().tab_stop(true)
                    .tooltip(|_, cx| cx.new(|_| PlaylistOriginTip).into())
                    .bg(surface).border_1().border_color(border)
                    .flex().items_center().justify_center().cursor_pointer()
                    .text_size(px(13.)).text_color(label)
                    .child(origin_icon(18., label))
                    .child(twilight_ui::l(locale, "来源", "Source"))
                    .on_click(move |_, _, cx| {
                        actions.dispatch(&PlayingMusicAction::OpenSourcePlaylist);
                        cx.stop_propagation();
                    }), "button", &["playlist-origin-button"],
                    move |style| style.bg(hover).border_color(hover_border)))
            })
            .child(
                css::control(div()
                    .id("pm-vis-btn").absolute().left(px(42.)).top(px(56.))
                    .child(instrument::marker(if m.visualizer_open {"vis-close"}else{"pm-vis-btn"}))
                    .w(px(40.0))
                    .h(px(40.0))
                    .role(gpui::Role::Button).aria_label(if m.visualizer_open {"返回封面"}else{"音频可视化"})
                    .rounded_full()
                    .bg(surface)
                    .text_color(label).text_size(px(16.))
                    .border_1()
                    .border_color(border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(move |_ev, _w, _cx| {
                        act_vis.dispatch(&PlayingMusicAction::ToggleVisualizer);
                    })
                    .child(css::InheritedIcon(if m.visualizer_open {"times"}else{"chart-bar"})),
                    "button",if m.visualizer_open {&["visualizer-toggle-button","visualizer-toggle-button--close"]}else{&["visualizer-toggle-button"]},
                    move |style| style.bg(hover).border_color(hover_border)),
            )
            // A visible door to the lyric customizer, next to the visualizer.
            .when(!m.visualizer_open, |d| {
                let act = self.actions.clone();
                d.child(css::control(div()
                    .id("pm-lyric-style-btn").absolute().left(px(92.)).top(px(56.))
                    .w(px(40.)).h(px(40.))
                    .role(gpui::Role::Button).aria_label("歌词个性化")
                    .rounded_full()
                    .bg(if m.customizer_open { hover } else { surface })
                    .border_1().border_color(border)
                    .flex().items_center().justify_center()
                    .cursor_pointer()
                    .on_click(move |_ev, _w, _cx| act.dispatch(&PlayingMusicAction::ToggleCustomizer))
                    .child(twilight_ui::icons::contribution_icon("ph ph-text-aa", px(19.), label)),
                    "button", &["lyric-style-button"],
                    move |style| style.bg(hover).border_color(hover_border)))
            })
            .when(!m.visualizer_open && !m.customizer_open, |d| {
                let act = self.actions.clone();
                d.child(css::control(div()
                    .id("pm-apple-page-btn").absolute().left(px(142.)).top(px(56.))
                    .w(px(40.)).h(px(40.))
                    .role(gpui::Role::Button)
                    .aria_label(twilight_ui::l(twilight_ui::ActiveLocaleState::current(cx), "切换到 Apple Music 风格", "Switch to Apple Music Style"))
                    .rounded_full()
                    .bg(surface)
                    .border_1().border_color(border)
                    .flex().items_center().justify_center()
                    .cursor_pointer()
                    .on_click(move |_ev, _w, _cx| act.dispatch(&PlayingMusicAction::SetLayout(twilight_core::NowPlayingLayout::AppleMusic)))
                    .child(twilight_ui::icons::contribution_icon("ph ph-quotes", px(19.), label)),
                    "button", &["lyric-style-button"],
                    move |style| style.bg(hover).border_color(hover_border)))
            })
    }
}
impl Render for PlayingMusicView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The Apple page and the visualizer draw the cover without the shared surface.
        if let Some(url) = &self.model.cover_url {
            twilight_ui::cover_sampling::keep_playback_cover(url, cx);
        }
        if self.shows_apple_page() {
            self.lyric_hint.leave(Instant::now());
            return self.render_apple(window, cx);
        }
        let viewport = window.viewport_size();
        let w = f32::from(viewport.width);
        let h = f32::from(viewport.height);
        let pose=self.switch.frame(self.model.visualizer_open,self.stage.full_motion,self.stage.motion_off,std::time::Instant::now());
        let paper = self.stage.background_color.unwrap_or(if self.model.theme_mode == ThemeMode::Light { 0xeceef3 } else { 0x0b0f15 });
        if pose.is_some() {
            window.request_animation_frame();
        }
        #[cfg(windows)]
        let fx=pose.map(|p|{
            let surface:Arc<dyn gpui::CustomGpuSurface>=Arc::new(twilight_gpu_fx::stage_handoff::HandoffSurface{
                cache:self.switch_cache.clone(),zoom:p.zoom,offset_px:p.y*window.scale_factor(),
                opacity:p.opacity,background:paper,
            });
            div().absolute().inset_0().size_full().occlude()
                .child(gpui::surface(surface).size_full()).into_any_element()
        });
        #[cfg(windows)]
        let handoff = |stage: gpui::Stateful<gpui::Div>| stage.children(fx);
        #[cfg(not(windows))]
        let handoff = |stage: gpui::Stateful<gpui::Div>| {
            let Some(p) = pose else { return stage };
            div().id("playing-stage-handoff").relative().size_full().overflow_hidden()
                .child(twilight_gpu_fx::stage_handoff::HandoffSurface {
                    content: stage.into_any_element(), zoom: p.zoom, offset: px(p.y),
                    opacity: p.opacity, background: paper,
                })
                .child(div().absolute().inset_0().occlude())
        };
        if self.model.mv_enabled&&self.movie_animating&&!self.model.visualizer_open {window.request_animation_frame();}
        let watch=self.hud_watch(cx);
        if self.switch.displayed {
            self.lyric_hint.leave(Instant::now());
            let alpha=self.hud_alpha(self.model.customizer_open||self.context_menu.is_some(),window,cx);
            let hud=self.stage_hud(alpha,cx);
            return css::surface(handoff(self.instrument_page(window,cx)).child(hud).child(watch),"div",&["playing-music", "bg-fluid"])
                .playback_document(twilight_ui::ActiveThemeState::for_window(window, cx)).into_any_element();
        }
        let pending = self.pending_label_for(twilight_ui::ActiveLocaleState::current(cx));
        let g = stage::StageGeometry::resolve(
            w,
            h,
            self.model.lines.is_empty() && pending.is_none(),
            &self.model.appearance,
        )
        .clear_player_bar(h, self.viewport.bar_height as f32);
        let custom_backdrop = self.stage.page_background_ink.is_some();
        let background = (!custom_backdrop).then(|| self.render_backdrop(window, cx));
        if !g.single {
            self.viewport.refresh_style(cx);
            self.tick_viewport(w, h, g, window);
        }
        let hint = self.lyric_hint_layer(window, cx);
        // The first-run hint points at the style button, so it keeps the HUD up.
        let alpha = self.hud_alpha(self.model.customizer_open || self.context_menu.is_some() || hint.is_some(), window, cx);
        let hud = self.stage_hud(alpha, cx);
        let m = &self.model;
        let active_idx = self.controller.playhead.scroll_to_index;
        let mut root = div()
            .id("playing-music-page")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(!custom_backdrop, |root|root.bg(rgb(0x0b0e16)))
            .text_color(rgb(0xf8fafc))
            .overflow_hidden()
            .children(background);

        // mv_enabled is projected only after the decoder supplies its first video PTS.
        let cinema=m.mv_enabled && m.mv_mode==MvDisplayMode::Cinema;
        let now=std::time::Instant::now();
        let moving=self.cinema.frame(cinema,self.stage.full_motion,self.stage.motion_off,now);
        let alpha=1.-self.cinema.hidden;
        let y=if self.stage.full_motion||self.stage.motion_off {12.*self.cinema.hidden}else{0.};
        if !cinema||!m.mv_chrome_revealed{self.movie_exit_hover=false;}
        let dock_pose=self.cinema_dock.frame(cinema,m.mv_chrome_revealed,self.viewport.bar_height as f32,self.stage.full_motion,self.stage.motion_off,self.movie_exit_hover,now);
        let media=self.cinema_media.frame(m.mv_enabled,cinema,self.stage.mv_dark_text,self.stage.full_motion,self.stage.motion_off,now);
        if moving||dock_pose.moving||media.moving { window.request_animation_frame(); }
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){
            cx.update_global::<twilight_ui::audit::NativeUiAudit,_>(|audit,_|{audit.values.insert("pm-cinema-stage".into(),serde_json::json!({"hidden":cinema,"alpha":alpha,"y":y,"moving":moving,"clock":self.cinema.clock(now),"dock":dock_pose,"media":media}).to_string());});
        }
        let dock=dock_pose.mount.then(||{
            let d=self.movie_dock(w,active_idx,dock_pose,cx);
            if dock_pose.opacity==1. && dock_pose.y==0. {d.into_any_element()}else{twilight_ui::css_motion::translated_target(d,gpui::point(px(0.),px(dock_pose.y)),dock_pose.opacity).into_any_element()}
        });
        let cover=if alpha>0. {
            let cover_block = self.render_cover_column(g, w, cx);
            let lyric_col = self.lyric_column(g, pending, window, cx);
            let mut layout = div()
                .w_full()
                .h_full()
                .max_w(px(g.max_width))
                .mx_auto()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(if g.single { 0. } else { g.gap }))
                .when(g.stacked && !g.single, |d| d.flex_col());
            layout = layout.child(cover_block);
            if !g.single {
                layout = layout.child(lyric_col);
            }
            let stage = css::surface(div()
                    .absolute()
                    .inset_0()
                    .pt(px(g.top))
                    .pb(px(g.bottom))
                    .px(px(g.pad_x))
                    .child(css::surface(layout,"main",if g.single {&["layout","layout--single"]}else{&["layout"]})),
                "div",if g.single {&["stage"]}else{&["stage","stage--lyrics"]});
            let cover=css::surface(div().absolute().inset_0().size_full().child(stage),"div",&["playback-cover-view"]);
            Some(if moving||alpha<1. {twilight_ui::css_motion::translated_target(cover,gpui::point(px(0.),px(y)),alpha).into_any_element()}else{cover.into_any_element()})
        }else{None};
        if media.mount||dock_pose.mount{
            let mut movie=div().absolute().inset_0().size_full().overflow_hidden().when(cinema,|d|d.bg(gpui::Hsla::black()));
            if m.mv_enabled && let Some(surface)=&self.mv_surface {
                movie=movie.child(div().absolute().inset_0().child(gpui::surface(surface.player_plane(m.mv_mode,media.picture)).size_full()));
            }
            if !cinema{movie=movie.child(div().absolute().inset_0().bg(gpui::Rgba{r:media.tint,g:media.tint,b:media.tint,a:0.16}));}
            let movie=movie.children(dock);
            let movie=if media.group<1.{twilight_ui::css_motion::translated_target(movie,Default::default(),media.group).into_any_element()}else{movie.into_any_element()};
            root=root.child(div().absolute().inset_0().size_full().child(movie_layers::MovieLayers{movie,cover,cinema}));
        }else{root=root.children(cover);}
        root = handoff(root).when(!m.mv_enabled||m.mv_mode!=MvDisplayMode::Cinema||m.mv_chrome_revealed,|d|d.child(hud)).children(hint).child(watch).on_mouse_down(
            MouseButton::Right,
            cx.listener(|view, e: &gpui::MouseDownEvent, w, cx| {
                view.open_stage_menu(e.position, None, w, cx);
            }),
        );
        if let Some((pos, metadata)) = &self.context_menu {
            root = root.child(self.render_stage_menu(*pos, metadata.clone(), cx));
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

        css::surface(root,"div",&["playing-music",match self.stage.backdrop {
            twilight_core::NowPlayingBackground::Fluid=>"bg-fluid",
            twilight_core::NowPlayingBackground::Blur=>"bg-blur",
            twilight_core::NowPlayingBackground::Solid=>"bg-solid",
        }]).playback_document(twilight_ui::ActiveThemeState::for_window(window, cx)).into_any_element()
    }
}

pub fn format_time_sec(sec: f64) -> String {
    if !sec.is_finite() || sec < 0.0 {
        return "0:00".to_string();
    }
    let s = sec.floor() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn format_time_chip(position_sec: f64, duration_sec: f64) -> String {
    format!("{} / {}", format_time_sec(position_sec), format_time_sec(duration_sec))
}

#[cfg(test)]
mod lyric_hint_tests {
    use super::{Duration, HintFrame, Instant, LyricHint};

    fn assert_quiet(frame: HintFrame, wake_at: Option<Instant>) {
        assert!(frame.bubble.is_none());
        assert!(!frame.animate);
        assert_eq!(frame.wake_at, wake_at);
    }

    #[test]
    fn paused_hint_only_animates_during_pulses_and_exit() {
        let mut hint = LyricHint::default();
        let start = Instant::now();
        let reveal = start + Duration::from_millis(1400);
        let end = reveal + Duration::from_secs(18);
        assert_quiet(hint.frame(start, false, false), None);
        assert_quiet(hint.frame(start, true, false), Some(reveal));
        assert_quiet(hint.frame(reveal - Duration::from_millis(1), true, false), Some(reveal));
        for ms in [0, 1350, 2699] {
            let frame = hint.frame(reveal + Duration::from_millis(ms), true, false);
            assert!(frame.animate && frame.bubble.is_some() && frame.wake_at.is_none());
        }
        for ms in [2700, 17999] {
            let frame = hint.frame(reveal + Duration::from_millis(ms), true, false);
            assert!(!frame.animate && frame.bubble.is_some());
            assert_eq!(frame.wake_at, Some(end));
        }
        let exit = hint.frame(end, true, false);
        assert!(exit.animate && exit.bubble.is_some() && exit.wake_at.is_none());
        assert_quiet(hint.frame(end + Duration::from_millis(280), true, false), None);
    }

    #[test]
    fn reduced_motion_still_expires_on_a_paused_page() {
        let mut hint = LyricHint::default();
        let start = Instant::now();
        let reveal = start + LyricHint::DELAY;
        assert_quiet(hint.frame(start, true, true), Some(reveal));
        let frame = hint.frame(reveal, true, true);
        assert!(!frame.animate && frame.bubble.is_some());
        assert_eq!(frame.wake_at, Some(reveal + LyricHint::LIFE));
        assert_quiet(hint.frame(reveal + LyricHint::LIFE, true, true), None);
    }

    #[test]
    fn early_leave_restarts_delay_but_late_return_does_not_replay() {
        let mut hint = LyricHint::default();
        let start = Instant::now();
        hint.frame(start, true, false);
        hint.leave(start + Duration::from_millis(250));
        let back = start + Duration::from_secs(3);
        let reveal = back + LyricHint::DELAY;
        assert_quiet(hint.frame(back, true, false), Some(reveal));
        assert!(hint.frame(reveal, true, false).animate);
        hint.leave(reveal + Duration::from_secs(1));
        assert_quiet(hint.frame(reveal + Duration::from_secs(30), true, false), None);
    }

    #[test]
    fn dismissal_cancels_timeout_and_does_not_restart_the_intro() {
        let mut hint = LyricHint::default();
        let start = Instant::now();
        hint.frame(start, true, false);
        assert_quiet(hint.frame(start + Duration::from_secs(1), false, false), None);
        let back = start + Duration::from_secs(2);
        hint.frame(back, true, false);
        let visible = back + Duration::from_secs(5);
        assert!(hint.frame(visible, true, false).wake_at.is_some());
        let exit = hint.frame(visible, false, false);
        assert!(exit.animate && exit.wake_at.is_none());
        assert_quiet(hint.frame(visible + LyricHint::OUT, true, false), None);
    }
}

#[cfg(test)]
mod time_chip_tests {
    use super::{format_time_chip, format_time_sec};

    #[test]
    fn format_time_sec_guards_non_finite_and_negative_values() {
        assert_eq!(format_time_sec(f64::NAN), "0:00");
        assert_eq!(format_time_sec(f64::INFINITY), "0:00");
        assert_eq!(format_time_sec(f64::NEG_INFINITY), "0:00");
        assert_eq!(format_time_sec(-1.5), "0:00");
        assert_eq!(format_time_sec(0.0), "0:00");
        assert_eq!(format_time_sec(24.9), "0:24");
        assert_eq!(format_time_chip(7.2, 24.0), "0:07 / 0:24");
    }
}
