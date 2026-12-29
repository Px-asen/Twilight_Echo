//! Audio metadata & identity tag reader, ReplayGain / EBU R128 Q7.8 normalization,
//! and embedded artwork / CUE / lyrics extraction.

use std::collections::HashSet;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use lofty::ape::ApeFile;
use lofty::config::ParseOptions;
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::flac::FlacFile;
use lofty::id3::v2::{Frame, FrameFlags, SynchronizedTextFrame, TimestampFormat};
use lofty::mp4::{AtomData, AtomIdent, AudioObjectType, Ilst, Mp4Codec, Mp4File, Mp4Properties};
use lofty::mpeg::MpegFile;
use lofty::ogg::{OpusFile, VorbisFile};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag, TagType};
use serde::{Deserialize, Serialize};

use crate::audio_formats::{
    NcmFileIdentity, WaveMetadata, choose_decoded_wave_text, decode_ncm_comment_identity,
    ncm_file_tag_matches, read_dff_metadata, read_dsf_metadata, read_mp4_alac_format,
    read_wave_metadata, repair_mojibake_text,
};
use crate::error::{MediaError, Result};

pub const REPLAYGAIN2_REFERENCE_LUFS: f64 = -18.0;
pub const R128_REFERENCE_LUFS: f64 = -23.0;
pub const IDENTITY_TAG_CHAR_BUDGET: usize = 16_384;
pub const IDENTITY_TAG_MAX_LIST_ITEMS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackTagOrigin {
    AudioTag,
    Cue,
    Filename,
    Manual,
    Legacy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackTagValue<T> {
    pub value: T,
    pub origin: TrackTagOrigin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackIdentityScope {
    AudioFile,
    CueTrack,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicBrainzIds {
    #[serde(default)]
    pub artist_ids: Vec<String>,
    #[serde(default)]
    pub album_artist_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_track_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_group_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleFileIdentity {
    pub recording_id: String,
    pub release_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storefront_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackIdentityTags {
    pub version: u8,
    pub scope: TrackIdentityScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ncm: Option<NcmFileIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apple: Option<AppleFileIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<TrackTagValue<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<TrackTagValue<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artists: Option<TrackTagValue<Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<TrackTagValue<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<TrackTagValue<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_artists: Option<TrackTagValue<Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genres: Option<TrackTagValue<Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<TrackTagValue<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_number: Option<TrackTagValue<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_total: Option<TrackTagValue<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_number: Option<TrackTagValue<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_total: Option<TrackTagValue<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub musicbrainz: Option<MusicBrainzIds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isrcs: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub barcode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_numbers: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
}

fn clip_text_budget(s: &mut String, remaining: &mut usize, truncated: &mut bool) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        s.clear();
        return false;
    }
    let limit = 2048.min(*remaining);
    let mut end_byte = trimmed.len();
    for (count, (idx, _)) in trimmed.char_indices().enumerate() {
        if count >= limit {
            end_byte = idx;
            *truncated = true;
            break;
        }
    }
    let kept = trimmed[..end_byte].to_string();
    let used = kept.chars().count();
    *remaining = remaining.saturating_sub(used);
    *s = kept;
    !s.is_empty()
}

fn clip_list_budget(items: &mut Vec<String>, remaining: &mut usize, truncated: &mut bool) {
    if items.len() > IDENTITY_TAG_MAX_LIST_ITEMS {
        items.truncate(IDENTITY_TAG_MAX_LIST_ITEMS);
        *truncated = true;
    }
    items.retain_mut(|item| clip_text_budget(item, remaining, truncated));
}

impl TrackIdentityTags {
    pub fn new(scope: TrackIdentityScope) -> Self {
        Self {
            version: 1,
            scope,
            ncm: None,
            apple: None,
            title: None,
            artist: None,
            artists: None,
            album: None,
            album_artist: None,
            album_artists: None,
            genres: None,
            duration_seconds: None,
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            musicbrainz: None,
            isrcs: None,
            barcode: None,
            catalog_numbers: None,
            truncated: None,
        }
    }

    pub fn enforce_budget(&mut self) {
        let mut remaining = IDENTITY_TAG_CHAR_BUDGET;
        let mut truncated = self.truncated.unwrap_or(false);

        for opt in [
            &mut self.title,
            &mut self.artist,
            &mut self.album,
            &mut self.album_artist,
        ] {
            if let Some(field) = opt
                && !clip_text_budget(&mut field.value, &mut remaining, &mut truncated)
            {
                *opt = None;
            }
        }
        for opt in [&mut self.artists, &mut self.album_artists, &mut self.genres] {
            if let Some(field) = opt {
                clip_list_budget(&mut field.value, &mut remaining, &mut truncated);
                if field.value.is_empty() {
                    *opt = None;
                }
            }
        }
        if let Some(mb) = &mut self.musicbrainz {
            clip_list_budget(&mut mb.artist_ids, &mut remaining, &mut truncated);
            clip_list_budget(&mut mb.album_artist_ids, &mut remaining, &mut truncated);
            for id_opt in [
                &mut mb.recording_id,
                &mut mb.release_track_id,
                &mut mb.release_id,
                &mut mb.release_group_id,
            ] {
                if let Some(v) = id_opt
                    && !clip_text_budget(v, &mut remaining, &mut truncated)
                {
                    *id_opt = None;
                }
            }
        }
        if let Some(isrcs) = &mut self.isrcs {
            clip_list_budget(isrcs, &mut remaining, &mut truncated);
            if isrcs.is_empty() {
                self.isrcs = None;
            }
        }
        if let Some(barcode) = &mut self.barcode
            && !clip_text_budget(barcode, &mut remaining, &mut truncated)
        {
            self.barcode = None;
        }
        if let Some(cats) = &mut self.catalog_numbers {
            clip_list_budget(cats, &mut remaining, &mut truncated);
            if cats.is_empty() {
                self.catalog_numbers = None;
            }
        }
        if truncated {
            self.truncated = Some(true);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackArtistRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
}

pub fn file_artist_credits(tags: &TrackIdentityTags) -> Vec<TrackArtistRef> {
    if tags.scope != TrackIdentityScope::AudioFile {
        return Vec::new();
    }
    let names: Vec<&str> = if let Some(ncm) = &tags.ncm {
        ncm.artists.iter().map(|a| a.name.as_str()).collect()
    } else if let Some(artists) = &tags.artists
        && artists.origin == TrackTagOrigin::AudioTag
    {
        artists.value.iter().map(String::as_str).collect()
    } else {
        Vec::new()
    };

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in names {
        let clean = raw.trim();
        if clean.is_empty() {
            continue;
        }
        if seen.insert(clean.to_string()) {
            out.push(TrackArtistRef {
                id: None,
                name: clean.to_string(),
            });
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayGainTags {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gain_track_gain_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gain_album_gain_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gain_track_peak: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gain_album_peak: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r128_track_gain_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r128_album_gain_db: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessGainValues {
    pub replay_gain2_db: f64,
    pub r128_db: f64,
    pub r128_q78: i32,
    pub peak_linear: f64,
}

pub fn loudness_gain_values(integrated_lufs: f64, true_peak_db: f64) -> LoudnessGainValues {
    let replay_gain2_db = REPLAYGAIN2_REFERENCE_LUFS - integrated_lufs;
    let r128_db = R128_REFERENCE_LUFS - integrated_lufs;
    let r128_q78 = (r128_db * 256.0).round() as i32;
    let peak_linear = 10.0_f64.powf(true_peak_db / 20.0);
    LoudnessGainValues {
        replay_gain2_db,
        r128_db,
        r128_q78,
        peak_linear,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AcousticFingerprintEvidence {
    VerifiedAcoustic,
    MetadataCandidate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcousticFingerprint {
    pub algorithm: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<AcousticFingerprintEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedCover {
    pub mime_type: String,
    pub data: Vec<u8>,
    pub pic_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioMetadata {
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub artists: Vec<String>,
    pub album: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<String>,
    #[serde(default)]
    pub album_artists: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conductor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lyricist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movement: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isrc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_total: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_total: Option<u32>,
    pub duration_seconds: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit_depth: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u8>,
    pub replay_gain: ReplayGainTags,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedded_cue_sheet: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedded_lyrics: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<ExtractedCover>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_fingerprint: Option<AcousticFingerprint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ncm_identity: Option<NcmFileIdentity>,
    pub identity_tags: TrackIdentityTags,
}

fn parse_first_number(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    let mut start = None;
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'-' || b.is_ascii_digit() {
            start = Some(idx);
            break;
        }
    }
    let start = start?;
    let mut end = start + 1;
    let mut seen_dot = false;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_digit() {
            end += 1;
        } else if b == b'.' && !seen_dot {
            seen_dot = true;
            end += 1;
        } else {
            break;
        }
    }
    let val = trimmed[start..end].parse::<f64>().ok()?;
    val.is_finite().then_some(val)
}

pub fn normalize_gain_db(raw: &str) -> Option<f64> {
    let val = parse_first_number(raw)?;
    Some((val * 100.0).round() / 100.0)
}

pub fn normalize_peak(raw: &str) -> Option<f64> {
    let val = parse_first_number(raw)?;
    Some((val * 1_000_000.0).round() / 1_000_000.0)
}

/// R128 gains are stored as Q7.8 fixed point in Opus (`value / 256.0` dB),
/// or occasionally directly in dB (`|value| <= 64`).
pub fn normalize_r128_gain_db(raw: &str) -> Option<f64> {
    let val = parse_first_number(raw)?;
    let db = if val.abs() > 64.0 { val / 256.0 } else { val };
    Some((db * 100.0).round() / 100.0)
}

fn format_lrc_ms(ms: u32) -> String {
    let minutes = ms / 60_000;
    let seconds = (ms / 1_000) % 60;
    let millis = ms % 1_000;
    format!("[{minutes:02}:{seconds:02}.{millis:03}]")
}

fn format_sylt_frame(sylt: &SynchronizedTextFrame<'_>) -> Option<String> {
    if sylt.timestamp_format != TimestampFormat::MS || sylt.content.is_empty() {
        return None;
    }
    let mut lines = Vec::new();
    for (timestamp, text) in &sylt.content {
        let ts = format_lrc_ms(*timestamp);
        for part in text.lines() {
            lines.push(format!("{ts}{part}"));
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

// Only legacy tags may need recovery from mislabelled Latin-1 bytes. Reinterpreting
// decoded Unicode (e.g. Vorbis comments in FLAC) can turn "ör" into a CJK glyph.
fn decode_tag_text(tag: &Tag, raw: &str) -> String {
    match tag.tag_type() {
        TagType::VorbisComments | TagType::Mp4Ilst | TagType::Ape => raw.trim().to_owned(),
        _ => repair_mojibake_text(raw),
    }
}

fn split_multi_value_string(raw: &str) -> Vec<String> {
    let parts: Vec<&str> = raw.split([';', '/', '\0']).collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in parts {
        let t = part.trim();
        if t.is_empty() {
            continue;
        }
        let key = t.to_lowercase();
        if seen.insert(key) {
            out.push(t.chars().take(1024).collect());
            if out.len() >= IDENTITY_TAG_MAX_LIST_ITEMS {
                break;
            }
        }
    }
    out
}

// Keep the boundaries the container actually supplied. Delimiters in an explicit name
// (e.g. one of several Vorbis ARTIST fields) are data, not additional artists.
// Tags are in priority order and describe the same field: the first tag that has it
// wins, so a stale or lossy secondary copy (RIFF INFO, ID3v1 "???") is never appended.
fn collect_artist_fields(tags: &[&Tag], key: ItemKey) -> Vec<String> {
    tags.iter().map(|tag| {
        let mut seen = HashSet::new();
        tag.get_strings(key)
            .flat_map(|s| s.split('\0'))
            .map(|s| decode_tag_text(tag, s))
            .map(|s| s.trim().chars().take(1024).collect::<String>())
            .filter(|s| !s.is_empty() && seen.insert(s.to_lowercase()))
            .take(IDENTITY_TAG_MAX_LIST_ITEMS)
            .collect::<Vec<_>>()
    }).find(|values| !values.is_empty()).unwrap_or_default()
}

fn collect_text_values(tags: &[&Tag], key: ItemKey) -> Vec<String> {
    tags.iter().map(|tag| collect_tag_text_values(tag, key))
        .find(|values| !values.is_empty()).unwrap_or_default()
}

fn collect_tag_text_values(tag: &Tag, key: ItemKey) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in tag.get_strings(key) {
        let repaired = decode_tag_text(tag, raw);
        let t = repaired.trim();
        if t.is_empty() {
            continue;
        }
        if t.contains(';') || t.contains('\0') {
            for sub in split_multi_value_string(t) {
                if seen.insert(sub.to_lowercase()) {
                    out.push(sub);
                }
            }
        } else if seen.insert(t.to_lowercase()) {
            out.push(t.chars().take(1024).collect());
        }
        if out.len() >= IDENTITY_TAG_MAX_LIST_ITEMS {
            break;
        }
    }
    out
}

fn first_clean_text(tags: &[&Tag], keys: &[ItemKey], max_chars: usize) -> Option<String> {
    for key in keys {
        let vals = collect_text_values(tags, *key);
        if !vals.is_empty() {
            let joined = vals.join("; ");
            let clipped: String = joined.trim().chars().take(max_chars).collect();
            if !clipped.is_empty() {
                return Some(clipped);
            }
        }
    }
    None
}

fn parse_positive_u32(raw: &str) -> Option<u32> {
    let prefix = raw.split('/').next()?.trim();
    prefix.parse::<u32>().ok().filter(|&n| n > 0)
}

fn first_u32(tags: &[&Tag], keys: &[ItemKey]) -> Option<u32> {
    for key in keys {
        for tag in tags {
            if let Some(s) = tag.get_string(*key)
                && let Some(n) = parse_positive_u32(s)
            {
                return Some(n);
            }
        }
    }
    None
}

fn first_year(tags: &[&Tag]) -> Option<u32> {
    for key in [ItemKey::RecordingDate, ItemKey::Year, ItemKey::ReleaseDate] {
        for tag in tags {
            if let Some(s) = tag.get_string(key) {
                for win in s.as_bytes().windows(4) {
                    if win.iter().all(|b| b.is_ascii_digit())
                        && let Ok(ys) = std::str::from_utf8(win)
                        && let Ok(y) = ys.parse::<u32>()
                        && (1000..=9999).contains(&y)
                    {
                        return Some(y);
                    }
                }
            }
        }
    }
    None
}

fn extract_extra_container_fields(
    path: &Path,
    file_type: Option<FileType>,
) -> (Option<String>, Option<String>, Option<String>, Vec<String>) {
    let mut cue_sheet: Option<String> = None;
    let mut fingerprint: Option<String> = None;
    let mut sylt_lyrics: Option<String> = None;
    let mut raw_comments: Vec<String> = Vec::new();

    let Ok(file) = File::open(path) else {
        return (cue_sheet, fingerprint, sylt_lyrics, raw_comments);
    };
    let mut reader = BufReader::new(file);
    let opts = ParseOptions::new().read_properties(false);

    match file_type {
        Some(FileType::Flac) => {
            if let Ok(flac) = FlacFile::read_from(&mut reader, opts)
                && let Some(vc) = flac.vorbis_comments()
            {
                if let Some(cue) = vc.get("CUESHEET")
                    && !cue.trim().is_empty()
                    && cue.len() <= 2 * 1024 * 1024
                {
                    cue_sheet = Some(cue.to_string());
                }
                if let Some(fp) = vc
                    .get("ACOUSTID_FINGERPRINT")
                    .or_else(|| vc.get("CHROMAPRINT_FINGERPRINT"))
                {
                    fingerprint = Some(fp.trim().to_string());
                }
            }
        }
        Some(FileType::Vorbis) => {
            if let Ok(ogg) = VorbisFile::read_from(&mut reader, opts) {
                let vc = ogg.vorbis_comments();
                if let Some(cue) = vc.get("CUESHEET")
                    && !cue.trim().is_empty()
                    && cue.len() <= 2 * 1024 * 1024
                {
                    cue_sheet = Some(cue.to_string());
                }
                if let Some(fp) = vc
                    .get("ACOUSTID_FINGERPRINT")
                    .or_else(|| vc.get("CHROMAPRINT_FINGERPRINT"))
                {
                    fingerprint = Some(fp.trim().to_string());
                }
            }
        }
        Some(FileType::Opus) => {
            if let Ok(opus) = OpusFile::read_from(&mut reader, opts) {
                let vc = opus.vorbis_comments();
                if let Some(cue) = vc.get("CUESHEET")
                    && !cue.trim().is_empty()
                    && cue.len() <= 2 * 1024 * 1024
                {
                    cue_sheet = Some(cue.to_string());
                }
                if let Some(fp) = vc
                    .get("ACOUSTID_FINGERPRINT")
                    .or_else(|| vc.get("CHROMAPRINT_FINGERPRINT"))
                {
                    fingerprint = Some(fp.trim().to_string());
                }
            }
        }
        Some(FileType::Ape) => {
            if let Ok(ape) = ApeFile::read_from(&mut reader, opts)
                && let Some(tag) = ape.ape()
            {
                if let Some(cue) = tag.get("CUESHEET").and_then(|i| match i.value() {
                    lofty::tag::ItemValue::Text(s) => Some(s.as_str()),
                    _ => None,
                }) && !cue.trim().is_empty()
                    && cue.len() <= 2 * 1024 * 1024
                {
                    cue_sheet = Some(cue.to_string());
                }
                if let Some(cmt) = tag.get("Comment")
                    && let lofty::tag::ItemValue::Text(s) = cmt.value()
                {
                    raw_comments.push(s.to_string());
                }
            }
        }
        Some(FileType::Mpeg) => {
            if let Ok(mpeg) = MpegFile::read_from(&mut reader, opts)
                && let Some(id3v2) = mpeg.id3v2()
            {
                for frame in id3v2 {
                    match frame {
                        Frame::Binary(bin) if sylt_lyrics.is_none() && frame.id_str() == "SYLT" => {
                            if let Ok(st) =
                                SynchronizedTextFrame::parse(&bin.data, FrameFlags::default())
                            {
                                sylt_lyrics = format_sylt_frame(&st);
                            }
                        }
                        Frame::Comment(c) => {
                            raw_comments.push(repair_mojibake_text(&c.content));
                        }
                        Frame::UserText(ut) => {
                            let desc = ut.description.to_uppercase();
                            if desc == "CUESHEET"
                                && !ut.content.trim().is_empty()
                                && ut.content.len() <= 2 * 1024 * 1024
                            {
                                cue_sheet = Some(ut.content.to_string());
                            } else if (desc == "ACOUSTID_FINGERPRINT"
                                || desc == "CHROMAPRINT_FINGERPRINT")
                                && fingerprint.is_none()
                            {
                                fingerprint = Some(ut.content.trim().to_string());
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        _ => {}
    }

    (cue_sheet, fingerprint, sylt_lyrics, raw_comments)
}

fn format_name_for(file_type: FileType) -> &'static str {
    match file_type {
        FileType::Aac => "AAC",
        FileType::Aiff => "AIFF",
        FileType::Ape => "APE",
        FileType::Flac => "FLAC",
        FileType::Mpeg => "MP3",
        FileType::Mp4 => "MP4",
        FileType::Mpc => "MPC",
        FileType::Opus => "Opus",
        FileType::Vorbis => "Vorbis",
        FileType::Speex => "Speex",
        FileType::Wav => "WAV",
        FileType::WavPack => "WavPack",
        FileType::Custom(s) => s,
        _ => "Audio",
    }
}

fn m4a_format(props: &Mp4Properties) -> &'static str {
    use AudioObjectType::*;
    // Lofty also reports AAC for a bare `mp4a` entry without a decoder descriptor.
    // Require an AAC audio object type before advertising the codec.
    match (props.codec(), props.audio_object_type()) {
        (Some(Mp4Codec::ALAC), _) => "ALAC",
        (
            Some(Mp4Codec::AAC),
            Some(
                AacMain | AacLowComplexity | AacScalableSampleRate | AacLongTermPrediction
                | SpectralBandReplication | AACScalable | ParametricStereo
                | ErrorResilientAacLowComplexity | ErrorResilientAacLongTermPrediction
                | ErrorResilientAacScalable | ErrorResilientAacLowDelay
                | ErrorResilientAacEnhancedLowDelay,
            ),
        ) => "AAC",
        _ => "M4A",
    }
}

fn fallback_title_from_path(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown Title")
        .to_string()
}

fn mp4_field<'a>(tag: &'a Ilst, key: &[u8; 4]) -> Option<&'a AtomData> {
    let mut values = tag.into_iter()
        .filter(|a| a.ident() == &AtomIdent::Fourcc(*key))
        .flat_map(|a| a.data());
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

fn apple_identity(tag: &Ilst, path: &Path) -> Option<AppleFileIdentity> {
    // Lofty drops integer atoms wider than four bytes, which song and artist IDs past 2^32
    // need, so a store-tagged file missing one has its item list read directly.
    let store = mp4_field(tag, b"plID").is_some() || mp4_field(tag, b"sfID").is_some();
    let read = std::cell::OnceCell::new();
    let raw = || {
        read.get_or_init(|| {
            File::open(path)
                .and_then(|mut file| crate::mp4_store_ids::read_store_ids(&mut file))
                .unwrap_or_default()
        })
    };
    let id = |key: &[u8; 4]| {
        let value = match mp4_field(tag, key) {
            Some(AtomData::SignedInteger(v)) => u64::try_from(*v).ok()?,
            Some(AtomData::UnsignedInteger(v)) => u64::from(*v),
            // Lofty retains the eight-byte playlist/album ID as raw big endian data.
            Some(AtomData::Unknown { data, .. }) if key == b"plID" => {
                u64::from_be_bytes(data.as_slice().try_into().ok()?)
            }
            None if store => raw().iter().find(|(k, _)| k == key)?.1,
            _ => return None,
        };
        (value > 0 && value <= i64::MAX as u64).then(|| value.to_string())
    };
    Some(AppleFileIdentity {
        recording_id: id(b"cnID")?,
        release_id: id(b"plID")?,
        artist_id: id(b"atID"),
        storefront_id: id(b"sfID"),
    })
}

fn xid_isrc(tag: &Ilst) -> Option<String> {
    let (AtomData::UTF8(xid) | AtomData::UTF16(xid)) = mp4_field(tag, b"xid ")? else {
        return None;
    };
    let (prefix, code) = xid.trim().rsplit_once(':')?;
    let b = code.as_bytes();
    (prefix.rsplit(':').next()?.eq_ignore_ascii_case("isrc") && b.len() == 12
        && b[..2].iter().all(u8::is_ascii_alphabetic)
        && b[2..5].iter().all(u8::is_ascii_alphanumeric)
        && b[5..].iter().all(u8::is_ascii_digit))
        .then(|| code.to_ascii_uppercase())
}

pub fn read_audio_metadata(path: &Path, include_cover: bool) -> Result<AudioMetadata> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "dsf" || ext == "dff" {
        return read_dsd_audio_metadata(path, &ext, include_cover);
    }

    let wave_meta: Option<WaveMetadata> = if ext == "wav" || ext == "wave" {
        read_wave_metadata(path).ok().flatten()
    } else {
        None
    };

    let probe = Probe::open(path).map_err(|e| MediaError::Tag {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let probe = probe.guess_file_type().map_err(|e| MediaError::Tag {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let options = ParseOptions::new().read_cover_art(include_cover);
    // Converting to a generic TaggedFile drops the MP4 audio object type.
    let (tagged_file, m4a, apple, xid) = if ext == "m4a" && probe.file_type() == Some(FileType::Mp4) {
        Mp4File::read_from(&mut probe.into_inner(), options).map(|mp4| {
            let format = m4a_format(mp4.properties());
            let apple = mp4.ilst().and_then(|tag| apple_identity(tag, path));
            let xid = mp4.ilst().and_then(xid_isrc);
            (mp4.into(), Some(format), apple, xid)
        })
    } else {
        probe.options(options).read().map(|file| (file, None, None, None))
    }
    .map_err(|e| MediaError::Tag {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;

    let file_type = tagged_file.file_type();
    let props = tagged_file.properties();
    let mut tags_vec: Vec<&Tag> = Vec::new();
    if let Some(primary) = tagged_file.primary_tag() {
        tags_vec.push(primary);
    }
    for t in tagged_file.tags() {
        if !tags_vec
            .iter()
            .any(|existing| existing.tag_type() == t.tag_type())
        {
            tags_vec.push(t);
        }
    }

    let alac_format = if file_type == FileType::Mp4 && m4a != Some("AAC") {
        read_mp4_alac_format(path).ok().flatten()
    } else {
        None
    };

    let (extra_cue, extra_fp, extra_sylt, raw_comments) =
        extract_extra_container_fields(path, Some(file_type));

    let mut meta = build_metadata_from_tags(
        path,
        &tags_vec,
        wave_meta.as_ref(),
        alac_format.map(|a| (a.bit_depth, a.sample_rate)),
        Some(if alac_format.is_some() {
            "ALAC"
        } else if let Some(format) = m4a {
            format
        } else if let Some(w) = wave_meta.as_ref().and_then(|w| w.codec.as_deref()) {
            w
        } else {
            format_name_for(file_type)
        }),
        props.duration().as_secs_f64(),
        props.sample_rate(),
        props.audio_bitrate().or_else(|| props.overall_bitrate()),
        props.bit_depth(),
        props.channels(),
        extra_cue,
        extra_fp,
        extra_sylt,
        &raw_comments,
        include_cover,
    )?;
    meta.identity_tags.apple = apple;
    if let Some(code) = xid {
        meta.isrc.get_or_insert_with(|| code.clone());
        let codes = meta.identity_tags.isrcs.get_or_insert_default();
        if !codes.iter().any(|c| c.eq_ignore_ascii_case(&code)) {
            codes.push(code);
            meta.identity_tags.enforce_budget();
        }
    }
    Ok(meta)
}

fn read_dsd_audio_metadata(path: &Path, ext: &str, include_cover: bool) -> Result<AudioMetadata> {
    let info = if ext == "dsf" {
        read_dsf_metadata(path)?
    } else {
        read_dff_metadata(path)?
    }
    .ok_or_else(|| MediaError::Tag {
        path: path.to_path_buf(),
        message: format!("Invalid {} container", ext.to_uppercase()),
    })?;

    let mut sylt_lyrics = None;
    let mut raw_comments = Vec::new();
    let mut extra_cue = None;
    let mut extra_fp = None;

    if let Some(id3v2) = &info.id3v2_tag {
        for frame in id3v2 {
            match frame {
                Frame::Binary(bin) if sylt_lyrics.is_none() && frame.id_str() == "SYLT" => {
                    if let Ok(st) = SynchronizedTextFrame::parse(&bin.data, FrameFlags::default()) {
                        sylt_lyrics = format_sylt_frame(&st);
                    }
                }
                Frame::Comment(c) => {
                    raw_comments.push(repair_mojibake_text(&c.content));
                }
                Frame::UserText(ut) => {
                    let desc = ut.description.to_uppercase();
                    if desc == "CUESHEET" && !ut.content.trim().is_empty() {
                        extra_cue = Some(ut.content.to_string());
                    } else if (desc == "ACOUSTID_FINGERPRINT" || desc == "CHROMAPRINT_FINGERPRINT")
                        && extra_fp.is_none()
                    {
                        extra_fp = Some(ut.content.trim().to_string());
                    }
                }
                _ => {}
            }
        }
    }

    let tag_owned: Option<Tag> = info.id3v2_tag.map(Tag::from);
    let tags_vec: Vec<&Tag> = tag_owned.iter().collect();

    let bitrate = match (info.sample_rate, info.channels) {
        (Some(sr), Some(ch)) => Some(sr.saturating_mul(u32::from(ch))),
        _ => None,
    };

    build_metadata_from_tags(
        path,
        &tags_vec,
        None,
        None,
        Some(info.format_name),
        info.duration_seconds.unwrap_or(0.0),
        info.sample_rate,
        bitrate,
        Some(info.bit_depth),
        info.channels.and_then(|c| u8::try_from(c).ok()),
        extra_cue,
        extra_fp,
        sylt_lyrics,
        &raw_comments,
        include_cover,
    )
}

fn build_metadata_from_tags(
    path: &Path,
    tags_vec: &[&Tag],
    wave_meta: Option<&WaveMetadata>,
    alac: Option<(u8, u32)>,
    format_label: Option<&str>,
    lofty_duration: f64,
    lofty_sample_rate: Option<u32>,
    lofty_bitrate: Option<u32>,
    lofty_bit_depth: Option<u8>,
    lofty_channels: Option<u8>,
    extra_cue: Option<String>,
    extra_fp: Option<String>,
    extra_sylt: Option<String>,
    raw_comments: &[String],
    include_cover: bool,
) -> Result<AudioMetadata> {
    let fallback_title = fallback_title_from_path(path);
    let primary_title = first_clean_text(tags_vec, &[ItemKey::TrackTitle], 1024);
    let title = choose_decoded_wave_text(
        primary_title.as_deref(),
        wave_meta.and_then(|w| w.title.as_deref()),
    )
    .unwrap_or(fallback_title);

    let mut artists = collect_artist_fields(tags_vec, ItemKey::TrackArtists);
    if artists.is_empty() {
        artists = collect_artist_fields(tags_vec, ItemKey::TrackArtist);
    }
    let primary_artist = if !artists.is_empty() {
        Some(artists.join("; "))
    } else {
        first_clean_text(tags_vec, &[ItemKey::AlbumArtist], 1024)
    };

    let mut album_artists = collect_artist_fields(tags_vec, ItemKey::AlbumArtists);
    if album_artists.is_empty() {
        album_artists = collect_artist_fields(tags_vec, ItemKey::AlbumArtist);
    }
    let album_artist = (!album_artists.is_empty()).then(|| album_artists.join("; "));

    let artist = choose_decoded_wave_text(
        primary_artist.as_deref(),
        wave_meta.and_then(|w| w.artist.as_deref()),
    )
    .unwrap_or_else(|| "Unknown Artist".to_string());
    if artists.is_empty()
        && let Some(wa) = wave_meta.and_then(|w| w.artist.as_ref())
    {
        artists = vec![wa.trim().to_owned()].into_iter().filter(|s| !s.is_empty()).collect();
    }

    let primary_album = first_clean_text(tags_vec, &[ItemKey::AlbumTitle], 1024);
    let album = choose_decoded_wave_text(
        primary_album.as_deref(),
        wave_meta.and_then(|w| w.album.as_deref()),
    )
    .unwrap_or_else(|| "Unknown Album".to_string());

    let mut genres = collect_text_values(tags_vec, ItemKey::Genre);
    if genres.is_empty()
        && let Some(wg) = wave_meta.and_then(|w| w.genre.as_ref())
    {
        genres = split_multi_value_string(wg);
    }
    let genre = choose_decoded_wave_text(
        genres.first().map(String::as_str),
        wave_meta.and_then(|w| w.genre.as_deref()),
    );

    let year = first_year(tags_vec).or_else(|| wave_meta.and_then(|w| w.year));
    let release_date = first_clean_text(
        tags_vec,
        &[ItemKey::ReleaseDate, ItemKey::RecordingDate, ItemKey::Year],
        64,
    )
    .or_else(|| year.map(|y| y.to_string()));

    let composer = first_clean_text(tags_vec, &[ItemKey::Composer], 1024);
    let conductor = first_clean_text(tags_vec, &[ItemKey::Conductor], 1024);
    let lyricist = first_clean_text(tags_vec, &[ItemKey::Lyricist, ItemKey::Writer], 1024);
    let work = first_clean_text(
        tags_vec,
        &[
            ItemKey::Work,
            ItemKey::ContentGroup,
            ItemKey::AppleId3v2ContentGroup,
        ],
        1024,
    );
    let movement = first_clean_text(tags_vec, &[ItemKey::Movement], 1024);
    let disc_subtitle = first_clean_text(tags_vec, &[ItemKey::SetSubtitle], 1024);
    let initial_key = first_clean_text(tags_vec, &[ItemKey::InitialKey], 64);
    let isrcs = collect_text_values(tags_vec, ItemKey::Isrc);
    let isrc = isrcs
        .first()
        .map(|s| s.chars().take(64).collect::<String>());

    let bpm = tags_vec
        .iter()
        .find_map(|tag| {
            tag.get_string(ItemKey::Bpm)
                .or_else(|| tag.get_string(ItemKey::IntegerBpm))
                .and_then(parse_first_number)
        })
        .map(|v| (v * 100.0).round() / 100.0)
        .filter(|&v| v > 0.0 && v <= 999.0);

    let track_number = first_u32(tags_vec, &[ItemKey::TrackNumber])
        .or_else(|| wave_meta.and_then(|w| w.track_number));
    let track_total = first_u32(tags_vec, &[ItemKey::TrackTotal]);
    let disc_number = first_u32(tags_vec, &[ItemKey::DiscNumber]);
    let disc_total = first_u32(tags_vec, &[ItemKey::DiscTotal]);

    let mut all_comments = raw_comments.to_vec();
    for tag in tags_vec {
        for c in tag.get_strings(ItemKey::Comment) {
            all_comments.push(decode_tag_text(tag, c));
        }
        for c in tag.get_strings(ItemKey::Description) {
            all_comments.push(decode_tag_text(tag, c));
        }
    }

    let duration_seconds = if lofty_duration > 0.0 {
        lofty_duration
    } else {
        wave_meta.and_then(|w| w.duration).unwrap_or(0.0)
    };

    let mut ncm_identity = None;
    for raw in &all_comments {
        if let Some(parsed) = decode_ncm_comment_identity(raw)
            && ncm_file_tag_matches(&parsed, Some(&title), Some(&artist), Some(duration_seconds))
        {
            ncm_identity = Some(parsed);
            break;
        }
    }

    let comment = all_comments
        .into_iter()
        .find(|c| {
            let trimmed = c.trim();
            !trimmed.is_empty() && !trimmed.to_ascii_lowercase().starts_with("163 key(")
        })
        .map(|c| c.chars().take(4096).collect::<String>());

    let replay_gain = ReplayGainTags {
        replay_gain_track_gain_db: first_clean_text(tags_vec, &[ItemKey::ReplayGainTrackGain], 64)
            .as_deref()
            .and_then(normalize_gain_db),
        replay_gain_album_gain_db: first_clean_text(tags_vec, &[ItemKey::ReplayGainAlbumGain], 64)
            .as_deref()
            .and_then(normalize_gain_db),
        replay_gain_track_peak: first_clean_text(tags_vec, &[ItemKey::ReplayGainTrackPeak], 64)
            .as_deref()
            .and_then(normalize_peak),
        replay_gain_album_peak: first_clean_text(tags_vec, &[ItemKey::ReplayGainAlbumPeak], 64)
            .as_deref()
            .and_then(normalize_peak),
        r128_track_gain_db: first_clean_text(tags_vec, &[ItemKey::R128TrackGain], 64)
            .as_deref()
            .and_then(normalize_r128_gain_db),
        r128_album_gain_db: first_clean_text(tags_vec, &[ItemKey::R128AlbumGain], 64)
            .as_deref()
            .and_then(normalize_r128_gain_db),
    };

    let embedded_lyrics = tags_vec
        .iter()
        .find_map(|tag| {
            tag.get_string(ItemKey::Lyrics)
                .or_else(|| tag.get_string(ItemKey::UnsyncLyrics))
                .map(|s| s.to_string())
                .filter(|s| !s.trim().is_empty())
        })
        .or(extra_sylt);

    let fp_value = first_clean_text(tags_vec, &[ItemKey::AcoustIdFingerprint], 16_384).or(extra_fp);
    let audio_fingerprint = fp_value
        .filter(|v| !v.is_empty() && v.len() <= 16_384)
        .map(|value| AcousticFingerprint {
            algorithm: "chromaprint-v1".to_string(),
            value,
            evidence: Some(AcousticFingerprintEvidence::MetadataCandidate),
        });

    let cover = if include_cover {
        tags_vec
            .iter()
            .flat_map(|tag| tag.pictures())
            .find(|pic| pic.pic_type() == PictureType::CoverFront)
            .or_else(|| tags_vec.iter().flat_map(|tag| tag.pictures()).next())
            .map(|pic| ExtractedCover {
                mime_type: pic
                    .mime_type()
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_else(|| "application/octet-stream".to_string()),
                data: pic.data().to_vec(),
                pic_type: format!("{:?}", pic.pic_type()),
            })
    } else {
        None
    };

    let mut identity_tags = TrackIdentityTags::new(TrackIdentityScope::AudioFile);
    identity_tags.ncm = ncm_identity.clone();
    if let Some(t) = primary_title {
        identity_tags.title = Some(TrackTagValue {
            value: t,
            origin: TrackTagOrigin::AudioTag,
        });
    } else if let Some(wt) = wave_meta.and_then(|w| w.title.clone()) {
        identity_tags.title = Some(TrackTagValue {
            value: wt,
            origin: TrackTagOrigin::AudioTag,
        });
    } else {
        identity_tags.title = Some(TrackTagValue {
            value: fallback_title_from_path(path),
            origin: TrackTagOrigin::Filename,
        });
    }
    if !artists.is_empty() {
        identity_tags.artists = Some(TrackTagValue {
            value: artists.clone(),
            origin: TrackTagOrigin::AudioTag,
        });
        identity_tags.artist = Some(TrackTagValue {
            value: artists.join("; "),
            origin: TrackTagOrigin::AudioTag,
        });
    }
    if primary_album.is_some() || wave_meta.and_then(|w| w.album.as_ref()).is_some() {
        identity_tags.album = Some(TrackTagValue {
            value: album.clone(),
            origin: TrackTagOrigin::AudioTag,
        });
    }
    if !album_artists.is_empty() {
        identity_tags.album_artists = Some(TrackTagValue {
            value: album_artists.clone(),
            origin: TrackTagOrigin::AudioTag,
        });
        identity_tags.album_artist = album_artist.clone().map(|v| TrackTagValue {
            value: v,
            origin: TrackTagOrigin::AudioTag,
        });
    }
    if !genres.is_empty() {
        identity_tags.genres = Some(TrackTagValue {
            value: genres.clone(),
            origin: TrackTagOrigin::AudioTag,
        });
    }
    if duration_seconds > 0.0 {
        identity_tags.duration_seconds = Some(TrackTagValue {
            value: duration_seconds,
            origin: TrackTagOrigin::AudioTag,
        });
    }
    if let Some(tn) = track_number {
        identity_tags.track_number = Some(TrackTagValue {
            value: tn,
            origin: TrackTagOrigin::AudioTag,
        });
    }
    if let Some(tt) = track_total {
        identity_tags.track_total = Some(TrackTagValue {
            value: tt,
            origin: TrackTagOrigin::AudioTag,
        });
    }
    if let Some(dn) = disc_number {
        identity_tags.disc_number = Some(TrackTagValue {
            value: dn,
            origin: TrackTagOrigin::AudioTag,
        });
    }
    if let Some(dt) = disc_total {
        identity_tags.disc_total = Some(TrackTagValue {
            value: dt,
            origin: TrackTagOrigin::AudioTag,
        });
    }

    let mb_artist_ids = collect_text_values(tags_vec, ItemKey::MusicBrainzArtistId);
    let mb_recording = first_clean_text(tags_vec, &[ItemKey::MusicBrainzRecordingId], 256);
    let mb_track = first_clean_text(tags_vec, &[ItemKey::MusicBrainzTrackId], 256);
    let mb_release = first_clean_text(tags_vec, &[ItemKey::MusicBrainzReleaseId], 256);
    let mb_rg = first_clean_text(tags_vec, &[ItemKey::MusicBrainzReleaseGroupId], 256);
    if !mb_artist_ids.is_empty()
        || mb_recording.is_some()
        || mb_track.is_some()
        || mb_release.is_some()
        || mb_rg.is_some()
    {
        identity_tags.musicbrainz = Some(MusicBrainzIds {
            artist_ids: mb_artist_ids,
            album_artist_ids: Vec::new(),
            recording_id: mb_recording,
            release_track_id: mb_track,
            release_id: mb_release,
            release_group_id: mb_rg,
        });
    }
    if !isrcs.is_empty() {
        identity_tags.isrcs = Some(isrcs);
    }
    identity_tags.barcode = first_clean_text(tags_vec, &[ItemKey::Barcode], 256);
    let cats = collect_text_values(tags_vec, ItemKey::CatalogNumber);
    if !cats.is_empty() {
        identity_tags.catalog_numbers = Some(cats);
    }
    identity_tags.enforce_budget();

    Ok(AudioMetadata {
        title,
        artist,
        artists,
        album,
        album_artist,
        album_artists,
        release_date,
        year,
        genre,
        genres,
        composer,
        conductor,
        lyricist,
        work,
        movement,
        disc_subtitle,
        comment,
        bpm,
        initial_key,
        isrc,
        track_number,
        track_total,
        disc_number,
        disc_total,
        duration_seconds,
        format: format_label.map(str::to_string),
        sample_rate: alac
            .map(|a| a.1)
            .or(lofty_sample_rate)
            .or_else(|| wave_meta.and_then(|w| w.sample_rate)),
        bitrate: lofty_bitrate.or_else(|| wave_meta.and_then(|w| w.bitrate)),
        bit_depth: alac
            .map(|a| u16::from(a.0))
            .or_else(|| lofty_bit_depth.map(u16::from))
            .or_else(|| wave_meta.and_then(|w| w.bit_depth)),
        channels: lofty_channels,
        replay_gain,
        embedded_cue_sheet: extra_cue,
        embedded_lyrics,
        cover,
        audio_fingerprint,
        ncm_identity,
        identity_tags,
    })
}
