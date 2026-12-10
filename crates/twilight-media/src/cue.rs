//! CUE sheet decoding, virtual track resolution, security path validation,
//! stable track ID generation, and memoized directory indexing.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use encoding_rs::{GB18030, GBK, UTF_8};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{MediaError, Result};
use crate::tags::{
    ReplayGainTags, TrackIdentityScope, TrackIdentityTags, TrackTagOrigin, TrackTagValue,
    normalize_gain_db, normalize_peak,
};

pub const MAX_CUE_BYTES: usize = 2 * 1024 * 1024;
pub const CUE_FRAME_RATE: f64 = 75.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CueEncoding {
    Utf8Bom,
    Utf8,
    Gb18030,
    Gbk,
}

impl CueEncoding {
    pub fn rank(self) -> u8 {
        match self {
            Self::Utf8Bom => 4,
            Self::Utf8 => 3,
            Self::Gbk => 2,
            Self::Gb18030 => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueRange {
    pub start_seconds: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_seconds: Option<f64>,
    #[serde(default)]
    pub pregap_seconds: f64,
    #[serde(default)]
    pub source_pregap_seconds: f64,
    #[serde(default)]
    pub virtual_pregap_seconds: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueTrackDefinition {
    pub track_number: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index00_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index01_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pregap_directive_seconds: Option<f64>,
    #[serde(default)]
    pub replay_gain: ReplayGainTags,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedCueSheet {
    pub encoding: CueEncoding,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default)]
    pub replay_gain: ReplayGainTags,
    #[serde(default)]
    pub file_refs: Vec<String>,
    pub tracks: Vec<CueTrackDefinition>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedCueTrack {
    pub id: String,
    pub track_number: u32,
    pub title: String,
    pub artist: String,
    pub album: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    pub file_path: PathBuf,
    pub cue_sheet_path: PathBuf,
    pub cue_encoding: CueEncoding,
    pub cue_range: CueRange,
    pub duration_seconds: f64,
    pub source_duration_seconds: f64,
    pub replay_gain: ReplayGainTags,
    pub identity_tags: TrackIdentityTags,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CueBaseTrackMetadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub disc_subtitle: Option<String>,
    pub date: Option<String>,
    pub genre: Option<String>,
    pub replay_gain: ReplayGainTags,
}

/// Checks for unambiguous 4-byte GB18030 sequences:
/// b0 in 0x81..=0xFE, b1 in 0x30..=0x39, b2 in 0x81..=0xFE, b3 in 0x30..=0x39.
pub fn contains_gb18030_four_byte_sequence(bytes: &[u8]) -> bool {
    bytes.windows(4).any(|w| {
        (0x81..=0xFE).contains(&w[0])
            && (0x30..=0x39).contains(&w[1])
            && (0x81..=0xFE).contains(&w[2])
            && (0x30..=0x39).contains(&w[3])
    })
}

fn looks_like_cue_text(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim_start();
        let upper = trimmed
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        matches!(upper.as_str(), "FILE" | "TRACK" | "TITLE" | "PERFORMER")
    })
}

pub fn decode_cue(bytes: &[u8]) -> Result<(String, CueEncoding)> {
    if bytes.len() > MAX_CUE_BYTES {
        return Err(MediaError::LimitExceeded(
            "CUE sheet exceeds 2 MiB limit".into(),
        ));
    }

    let (text, encoding) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let rest = &bytes[3..];
        let s = UTF_8
            .decode_without_bom_handling_and_without_replacement(rest)
            .ok_or_else(|| MediaError::Encoding("Invalid UTF-8 BOM CUE sheet".into()))?;
        (s.into_owned(), CueEncoding::Utf8Bom)
    } else if let Some(s) = UTF_8.decode_without_bom_handling_and_without_replacement(bytes) {
        (s.into_owned(), CueEncoding::Utf8)
    } else if contains_gb18030_four_byte_sequence(bytes) {
        let (s, _, had_err) = GB18030.decode(bytes);
        if had_err {
            return Err(MediaError::Encoding("Invalid GB18030 CUE sheet".into()));
        }
        (s.into_owned(), CueEncoding::Gb18030)
    } else if let Some(s) = GBK.decode_without_bom_handling_and_without_replacement(bytes) {
        (s.into_owned(), CueEncoding::Gbk)
    } else {
        let (s, _, _) = GB18030.decode(bytes);
        (s.into_owned(), CueEncoding::Gb18030)
    };

    if !looks_like_cue_text(&text) {
        return Err(MediaError::Cue(
            "Content does not resemble a valid CUE sheet".into(),
        ));
    }

    Ok((text, encoding))
}

pub fn parse_cue_timestamp(raw: &str) -> Option<f64> {
    let mut parts = raw.trim().split(':');
    let mins: f64 = parts.next()?.parse().ok()?;
    let secs: u32 = parts.next()?.parse().ok()?;
    let frames: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || secs >= 60 || frames >= 75 {
        return None;
    }
    Some(mins * 60.0 + f64::from(secs) + f64::from(frames) / CUE_FRAME_RATE)
}

fn unquote_cue_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        trimmed[1..trimmed.len() - 1].replace("\\\"", "\"")
    } else {
        trimmed.to_string()
    }
}

fn read_cue_directive_value(line: &str, directive: &str) -> Option<String> {
    let trimmed = line.trim();
    let prefix_len = directive.len();
    if trimmed.len() <= prefix_len {
        return None;
    }
    if !trimmed[..prefix_len].eq_ignore_ascii_case(directive) {
        return None;
    }
    let after = &trimmed[prefix_len..];
    if !after.starts_with(char::is_whitespace) {
        return None;
    }
    let val = unquote_cue_text(after);
    (!val.is_empty()).then_some(val)
}

fn parse_file_directive(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.len() < 5 || !trimmed[..4].eq_ignore_ascii_case("FILE") {
        return None;
    }
    let after = trimmed[4..].trim_start();
    if let Some(rest) = after.strip_prefix('"') {
        let close = rest.find('"')?;
        let name = rest[..close].trim();
        return (!name.is_empty()).then(|| name.to_string());
    }
    let mut parts = after.split_whitespace();
    let first = parts.next()?.trim();
    (!first.is_empty()).then(|| first.to_string())
}

pub fn parse_cue_sheet(raw_text: &str, encoding: CueEncoding) -> Result<ParsedCueSheet> {
    let track_re = Regex::new(r"(?i)^TRACK\s+(\d{1,3})\s+AUDIO(?:\s|$)").expect("valid regex");
    let index_re =
        Regex::new(r"(?i)^INDEX\s+(\d{2})\s+(\d+:\d{2}:\d{2})(?:\s|$)").expect("valid regex");
    let pregap_re = Regex::new(r"(?i)^PREGAP\s+(\d+:\d{2}:\d{2})(?:\s|$)").expect("valid regex");
    let rem_re = Regex::new(r"(?i)^REM\s+([A-Z0-9_]+)\s+(.+)$").expect("valid regex");

    let mut sheet = ParsedCueSheet {
        encoding,
        title: None,
        performer: None,
        composer: None,
        disc_subtitle: None,
        date: None,
        genre: None,
        replay_gain: ReplayGainTags::default(),
        file_refs: Vec::new(),
        tracks: Vec::new(),
    };

    let mut current_file: Option<String> = None;
    let mut current_track: Option<CueTrackDefinition> = None;

    for raw_line in raw_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if let Some(caps) = rem_re.captures(line) {
            let key = caps[1].to_ascii_uppercase();
            let val = unquote_cue_text(&caps[2]);
            if !val.is_empty() {
                match key.as_str() {
                    "DISCSUBTITLE" if current_track.is_none() => sheet.disc_subtitle = Some(val),
                    "DATE" if current_track.is_none() => sheet.date = Some(val),
                    "GENRE" if current_track.is_none() => sheet.genre = Some(val),
                    "REPLAYGAIN_ALBUM_GAIN" => {
                        sheet.replay_gain.replay_gain_album_gain_db = normalize_gain_db(&val);
                    }
                    "REPLAYGAIN_ALBUM_PEAK" => {
                        sheet.replay_gain.replay_gain_album_peak = normalize_peak(&val);
                    }
                    "REPLAYGAIN_TRACK_GAIN" => {
                        if let Some(track) = &mut current_track {
                            track.replay_gain.replay_gain_track_gain_db = normalize_gain_db(&val);
                        } else {
                            sheet.replay_gain.replay_gain_track_gain_db = normalize_gain_db(&val);
                        }
                    }
                    "REPLAYGAIN_TRACK_PEAK" => {
                        if let Some(track) = &mut current_track {
                            track.replay_gain.replay_gain_track_peak = normalize_peak(&val);
                        } else {
                            sheet.replay_gain.replay_gain_track_peak = normalize_peak(&val);
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }

        if let Some(file_ref) = parse_file_directive(line) {
            current_file = Some(file_ref.clone());
            if !sheet
                .file_refs
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&file_ref))
            {
                sheet.file_refs.push(file_ref);
            }
            continue;
        }

        if let Some(caps) = track_re.captures(line) {
            if let Some(prev) = current_track.take() {
                sheet.tracks.push(prev);
            }
            let num: u32 = caps[1].parse().unwrap_or(0);
            if num > 0 {
                current_track = Some(CueTrackDefinition {
                    track_number: num,
                    title: None,
                    performer: None,
                    composer: None,
                    file_ref: current_file.clone(),
                    index00_seconds: None,
                    index01_seconds: None,
                    pregap_directive_seconds: None,
                    replay_gain: ReplayGainTags::default(),
                });
            }
            continue;
        }

        if let Some(caps) = index_re.captures(line)
            && let Some(track) = &mut current_track
            && let Some(seconds) = parse_cue_timestamp(&caps[2])
        {
            match &caps[1] {
                "00" => track.index00_seconds = Some(seconds),
                "01" => track.index01_seconds = Some(seconds),
                _ => {}
            }
            continue;
        }

        if let Some(caps) = pregap_re.captures(line)
            && let Some(track) = &mut current_track
            && let Some(seconds) = parse_cue_timestamp(&caps[1])
        {
            track.pregap_directive_seconds = Some(seconds);
            continue;
        }

        if let Some(title) = read_cue_directive_value(line, "TITLE") {
            if let Some(track) = &mut current_track {
                track.title = Some(title);
            } else {
                sheet.title = Some(title);
            }
            continue;
        }
        if let Some(perf) = read_cue_directive_value(line, "PERFORMER") {
            if let Some(track) = &mut current_track {
                track.performer = Some(perf);
            } else {
                sheet.performer = Some(perf);
            }
            continue;
        }
        if let Some(comp) = read_cue_directive_value(line, "SONGWRITER") {
            if let Some(track) = &mut current_track {
                track.composer = Some(comp);
            } else {
                sheet.composer = Some(comp);
            }
        }
    }

    if let Some(last) = current_track.take() {
        sheet.tracks.push(last);
    }

    if sheet.tracks.is_empty() {
        return Err(MediaError::Cue("CUE sheet contains no AUDIO tracks".into()));
    }

    Ok(sheet)
}

pub fn decode_and_parse_cue(bytes: &[u8]) -> Result<ParsedCueSheet> {
    let (text, encoding) = decode_cue(bytes)?;
    parse_cue_sheet(&text, encoding)
}

/// Validates that `referenced_file` is a relative path within `cue_dir` and has
/// one of the allowed audio extensions.
pub fn resolve_cue_audio_path(
    cue_dir: &Path,
    referenced_file: &str,
    allowed_extensions: &[&str],
) -> Result<PathBuf> {
    let trimmed = referenced_file.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(MediaError::Cue("CUE referenced audio path is empty".into()));
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err(MediaError::Cue(
            "CUE referenced audio path must be relative".into(),
        ));
    }
    if trimmed.len() >= 2 && trimmed.as_bytes()[1] == b':' {
        return Err(MediaError::Cue(
            "CUE referenced audio path must be relative".into(),
        ));
    }

    let rel = trimmed.replace('\\', "/");
    let mut joined = cue_dir.to_path_buf();
    for segment in Path::new(&rel).components() {
        match segment {
            Component::Normal(part) => joined.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(MediaError::Cue(
                    "CUE referenced audio path escapes its containing directory".into(),
                ));
            }
        }
    }

    let ext_lower = joined
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{}", s.to_ascii_lowercase()))
        .unwrap_or_default();
    if !allowed_extensions.is_empty()
        && !allowed_extensions
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(&ext_lower))
    {
        return Err(MediaError::Cue(format!(
            "Unsupported CUE audio file extension: {ext_lower}"
        )));
    }

    Ok(joined)
}

fn canonical_or_normalized_string(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    });
    let s = resolved.to_string_lossy().to_string();
    #[cfg(windows)]
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    s
}

/// Exact formula matching Electron `cueLibrary.ts`:
/// `"local:cue:" + sha256("${resolve(audioPath)}\0${resolve(cuePath)}\0${trackNumber}")[0..24]`.
pub fn stable_cue_track_id(audio_path: &Path, cue_path: &Path, track_number: u32) -> String {
    let a = canonical_or_normalized_string(audio_path);
    let c = canonical_or_normalized_string(cue_path);
    let key = format!("{a}\0{c}\0{track_number}");
    let digest = Sha256::digest(key.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("local:cue:{}", &hex[..24])
}

pub fn resolve_cue_tracks(
    sheet: &ParsedCueSheet,
    cue_path: &Path,
    audio_path: &Path,
    source_duration_seconds: f64,
    base: &CueBaseTrackMetadata,
) -> Vec<ResolvedCueTrack> {
    let cue_dir = cue_path.parent().unwrap_or_else(|| Path::new(""));
    let audio_name = audio_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();

    let matching_indices: Vec<usize> = sheet
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| match &t.file_ref {
            Some(f) => {
                let normalized_ref = f.replace('\\', "/");
                let candidate_name = Path::new(&normalized_ref)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(f.as_str());
                candidate_name.eq_ignore_ascii_case(audio_name) || sheet.file_refs.len() <= 1
            }
            None => true,
        })
        .map(|(i, _)| i)
        .collect();

    let mut out = Vec::with_capacity(matching_indices.len());
    for (pos, &idx) in matching_indices.iter().enumerate() {
        let track = &sheet.tracks[idx];
        let start_seconds = track
            .index01_seconds
            .or(track.index00_seconds)
            .unwrap_or(0.0);
        let next_start = matching_indices.get(pos + 1).and_then(|&next_idx| {
            sheet.tracks[next_idx]
                .index01_seconds
                .or(sheet.tracks[next_idx].index00_seconds)
        });

        let end_seconds =
            next_start.or((source_duration_seconds > 0.0).then_some(source_duration_seconds));
        let source_duration = end_seconds
            .map(|end| (end - start_seconds).max(0.0))
            .unwrap_or(0.0);

        let source_pregap = match (track.index00_seconds, track.index01_seconds) {
            (Some(i0), Some(i1)) if i1 > i0 => i1 - i0,
            _ => 0.0,
        };
        let virtual_pregap = track.pregap_directive_seconds.unwrap_or(0.0);
        let pregap = if virtual_pregap > 0.0 {
            virtual_pregap
        } else {
            source_pregap
        };
        let duration_seconds = source_duration + virtual_pregap;

        let resolved_title = track
            .title
            .clone()
            .or_else(|| base.title.clone())
            .unwrap_or_else(|| format!("Track {:02}", track.track_number));
        let resolved_artist = track
            .performer
            .clone()
            .or_else(|| sheet.performer.clone())
            .or_else(|| base.artist.clone())
            .unwrap_or_else(|| "Unknown Artist".to_string());
        let resolved_album = sheet
            .title
            .clone()
            .or_else(|| base.album.clone())
            .unwrap_or_else(|| "Unknown Album".to_string());
        let resolved_album_artist = sheet
            .performer
            .clone()
            .or_else(|| base.album_artist.clone());
        let resolved_disc_subtitle = sheet
            .disc_subtitle
            .clone()
            .or_else(|| base.disc_subtitle.clone());
        let resolved_date = sheet.date.clone().or_else(|| base.date.clone());
        let resolved_genre = sheet.genre.clone().or_else(|| base.genre.clone());

        let replay_gain = ReplayGainTags {
            replay_gain_track_gain_db: track
                .replay_gain
                .replay_gain_track_gain_db
                .or(sheet.replay_gain.replay_gain_track_gain_db)
                .or(base.replay_gain.replay_gain_track_gain_db),
            replay_gain_album_gain_db: sheet
                .replay_gain
                .replay_gain_album_gain_db
                .or(base.replay_gain.replay_gain_album_gain_db),
            replay_gain_track_peak: track
                .replay_gain
                .replay_gain_track_peak
                .or(sheet.replay_gain.replay_gain_track_peak)
                .or(base.replay_gain.replay_gain_track_peak),
            replay_gain_album_peak: sheet
                .replay_gain
                .replay_gain_album_peak
                .or(base.replay_gain.replay_gain_album_peak),
            r128_track_gain_db: base.replay_gain.r128_track_gain_db,
            r128_album_gain_db: base.replay_gain.r128_album_gain_db,
        };

        let mut id_tags = TrackIdentityTags::new(TrackIdentityScope::CueTrack);
        id_tags.title = Some(TrackTagValue {
            value: resolved_title.clone(),
            origin: TrackTagOrigin::Cue,
        });
        id_tags.artist = Some(TrackTagValue {
            value: resolved_artist.clone(),
            origin: TrackTagOrigin::Cue,
        });
        id_tags.artists = Some(TrackTagValue {
            value: vec![resolved_artist.clone()],
            origin: TrackTagOrigin::Cue,
        });
        id_tags.album = Some(TrackTagValue {
            value: resolved_album.clone(),
            origin: TrackTagOrigin::Cue,
        });
        if let Some(aa) = &resolved_album_artist {
            id_tags.album_artist = Some(TrackTagValue {
                value: aa.clone(),
                origin: TrackTagOrigin::Cue,
            });
            id_tags.album_artists = Some(TrackTagValue {
                value: vec![aa.clone()],
                origin: TrackTagOrigin::Cue,
            });
        }
        if let Some(g) = &resolved_genre {
            id_tags.genres = Some(TrackTagValue {
                value: vec![g.clone()],
                origin: TrackTagOrigin::Cue,
            });
        }
        if source_duration > 0.0 {
            id_tags.duration_seconds = Some(TrackTagValue {
                value: source_duration,
                origin: TrackTagOrigin::Cue,
            });
        }
        id_tags.track_number = Some(TrackTagValue {
            value: track.track_number,
            origin: TrackTagOrigin::Cue,
        });
        id_tags.track_total = Some(TrackTagValue {
            value: matching_indices.len() as u32,
            origin: TrackTagOrigin::Cue,
        });
        id_tags.enforce_budget();

        let _ = cue_dir;
        out.push(ResolvedCueTrack {
            id: stable_cue_track_id(audio_path, cue_path, track.track_number),
            track_number: track.track_number,
            title: resolved_title,
            artist: resolved_artist,
            album: resolved_album,
            album_artist: resolved_album_artist,
            composer: track.composer.clone().or_else(|| sheet.composer.clone()),
            disc_subtitle: resolved_disc_subtitle,
            date: resolved_date,
            genre: resolved_genre,
            file_path: audio_path.to_path_buf(),
            cue_sheet_path: cue_path.to_path_buf(),
            cue_encoding: sheet.encoding,
            cue_range: CueRange {
                start_seconds,
                end_seconds,
                pregap_seconds: pregap,
                source_pregap_seconds: source_pregap,
                virtual_pregap_seconds: virtual_pregap,
            },
            duration_seconds,
            source_duration_seconds: source_duration,
            replay_gain,
            identity_tags: id_tags,
        });
    }

    out
}

#[derive(Debug, Clone)]
pub struct CueMatchCandidate {
    pub cue_path: PathBuf,
    pub sheet: ParsedCueSheet,
    pub stem_matches_audio: bool,
}

pub fn select_preferred_cue_match(candidates: &[CueMatchCandidate]) -> Option<&CueMatchCandidate> {
    candidates.iter().max_by_key(|c| {
        let stem_rank = u8::from(c.stem_matches_audio);
        let single_file_rank = u8::from(c.sheet.file_refs.len() <= 1);
        let enc_rank = c.sheet.encoding.rank();
        let count_rank = c.sheet.tracks.len();
        (stem_rank, single_file_rank, enc_rank, count_rank)
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CueIndexMetrics {
    pub directory_reads: usize,
    pub cue_reads: usize,
}

pub struct CueDirectoryIndex {
    allowed_extensions: Vec<String>,
    dir_cue_files: HashMap<PathBuf, Vec<PathBuf>>,
    parsed_cues: HashMap<PathBuf, Option<ParsedCueSheet>>,
    seen_dirs: HashSet<PathBuf>,
    pub metrics: CueIndexMetrics,
}

impl CueDirectoryIndex {
    pub fn new(allowed_extensions: &[&str]) -> Self {
        Self {
            allowed_extensions: allowed_extensions
                .iter()
                .map(|s| s.to_ascii_lowercase())
                .collect(),
            dir_cue_files: HashMap::new(),
            parsed_cues: HashMap::new(),
            seen_dirs: HashSet::new(),
            metrics: CueIndexMetrics::default(),
        }
    }

    pub fn invalidate_directory(&mut self, dir: &Path) {
        self.seen_dirs.remove(dir);
        if let Some(paths) = self.dir_cue_files.remove(dir) {
            for p in paths {
                self.parsed_cues.remove(&p);
            }
        }
    }

    pub fn derive(
        &mut self,
        audio_path: &Path,
        source_duration_seconds: f64,
        base: &CueBaseTrackMetadata,
    ) -> Result<Option<Vec<ResolvedCueTrack>>> {
        let Some(dir) = audio_path.parent() else {
            return Ok(None);
        };
        let dir_buf = dir.to_path_buf();
        if !self.seen_dirs.contains(&dir_buf) {
            self.seen_dirs.insert(dir_buf.clone());
            self.metrics.directory_reads += 1;
            let mut cue_paths = Vec::new();
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("cue"))
                    {
                        cue_paths.push(path);
                    }
                }
            }
            cue_paths.sort();
            self.dir_cue_files.insert(dir_buf.clone(), cue_paths);
        }

        let cue_paths = self
            .dir_cue_files
            .get(&dir_buf)
            .cloned()
            .unwrap_or_default();
        if cue_paths.is_empty() {
            return Ok(None);
        }

        let audio_file_name = audio_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let audio_stem = audio_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let ext_refs: Vec<&str> = self.allowed_extensions.iter().map(String::as_str).collect();

        let mut matches = Vec::new();
        for cue_path in cue_paths {
            if !self.parsed_cues.contains_key(&cue_path) {
                self.metrics.cue_reads += 1;
                let parsed = fs::read(&cue_path)
                    .ok()
                    .and_then(|bytes| decode_and_parse_cue(&bytes).ok());
                self.parsed_cues.insert(cue_path.clone(), parsed);
            }
            let Some(Some(sheet)) = self.parsed_cues.get(&cue_path) else {
                continue;
            };

            let refs_audio = sheet.file_refs.iter().any(|fref| {
                resolve_cue_audio_path(dir, fref, &ext_refs)
                    .map(|p| {
                        p.file_name()
                            .and_then(|s| s.to_str())
                            .is_some_and(|n| n.eq_ignore_ascii_case(audio_file_name))
                    })
                    .unwrap_or(false)
            });
            if !refs_audio {
                continue;
            }

            let cue_stem = cue_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            matches.push(CueMatchCandidate {
                cue_path,
                sheet: sheet.clone(),
                stem_matches_audio: cue_stem.eq_ignore_ascii_case(audio_stem),
            });
        }

        let Some(best) = select_preferred_cue_match(&matches) else {
            return Ok(None);
        };
        let resolved = resolve_cue_tracks(
            &best.sheet,
            &best.cue_path,
            audio_path,
            source_duration_seconds,
            base,
        );
        Ok((!resolved.is_empty()).then_some(resolved))
    }
}
