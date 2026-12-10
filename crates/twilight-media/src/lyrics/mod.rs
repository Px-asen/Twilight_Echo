//! Multi-format lyrics engine: lossless encoding cascade, LRC & Enhanced Word-LRC,
//! NetEase YRC & JSON credits, QQ QRC (3DES + zlib + XML), AMLL TTML,
//! bilingual splitting, 1,500 ms translation alignment, sidecar atomic saving,
//! and priority source resolution.

pub mod builder;
pub mod encoding;
pub mod lrc_yrc;
pub mod qrc;
pub mod resolver;
pub mod voice_draft;
pub mod ttml;
mod ttml_rows;
pub use ttml_rows::parse_amll_playback_rows;

use serde::{Deserialize, Serialize};

pub use builder::{LAYER_MATCH_TOLERANCE_MS, build_lyric_lines, split_embedded_lyric_layers};
pub use encoding::{LyricsEncoding, MAX_LYRICS_BYTES, decode_lyrics};
pub use lrc_yrc::{
    extract_lyric_voice_tag, parse_netease_json_lyric_line, parse_plain_lyric_lines,
    parse_timed_lrc, parse_yrc, rewrite_lyric_voice_draft_rows, serialize_enhanced_lrc,
    serialize_lrc, serialize_lyric_voice_tag,
};
pub use qrc::{decrypt_qrc_bytes, encrypt_qrc_bytes, parse_qrc_lyrics, parse_qrc_xml};
pub use resolver::{
    DEFAULT_LYRICS_MANAGEMENT, LyricLayerSourceSelection, LyricSource, LyricSourcePreference,
    LyricTrackOverride, LyricsManagementDocument, MAX_LYRIC_OFFSET_MS, MAX_MANAGED_LYRIC_TRACKS,
    ManagedLyricsProjection, ResolveLyricsInput, ResolvedLyrics, ResolvedLyricsFailure,
    effective_lyric_offset_seconds, is_valid_lyrics_management_document,
    load_local_companion_lyrics, load_local_lyrics, project_lyric_display, project_managed_lyrics,
    resolve_lyrics_with_sources, validate_imported_lyrics, write_lyrics_atomically,
};
pub use ttml::{DUET_ONSET_TOLERANCE_SECONDS, parse_amll_ttml, parse_ttml_time};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    pub time: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_time: Option<f64>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_after: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LyricVoiceRole {
    Lead,
    Background,
    Harmony,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LyricVoiceLane {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricVoiceMetadata {
    pub role: LyricVoiceRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<LyricVoiceLane>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricVoiceLayer {
    pub voice_key: String,
    pub role: LyricVoiceRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<LyricVoiceLane>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_time: Option<f64>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<LyricWord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub romanization: Option<String>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub translation_words:Vec<LyricWord>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub romanization_words:Vec<LyricWord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimedLyricEntry {
    pub time: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_time: Option<f64>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<LyricWord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub romanization: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<LyricVoiceMetadata>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_time: Option<f64>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub romanization: Option<String>,
    pub timed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<LyricWord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voices: Option<Vec<LyricVoiceLayer>>,
}
