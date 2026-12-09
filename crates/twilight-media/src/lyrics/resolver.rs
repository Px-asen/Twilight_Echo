//! Lyrics management preferences, atomic `.lrc` sidecar writer, local/embedded
//! loader, and priority source resolution (`manual > local/embedded > amll > provider > online`).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::error::{MediaError, Result};
use crate::lyrics::LyricLine;
use crate::lyrics::encoding::{MAX_LYRICS_BYTES, decode_lyrics};
use crate::tags::read_audio_metadata;

pub const MAX_LYRIC_OFFSET_MS: i32 = 120_000;
pub const MAX_MANAGED_LYRIC_TRACKS: usize = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LyricSourcePreference {
    Auto,
    Local,
    Provider,
    Amll,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LyricLayerSourceSelection {
    Automatic,
    Local,
    Provider,
    Amll,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LyricSource {
    Manual,
    Embedded,
    Local,
    Amll,
    Provider,
    Online,
}

impl LyricSource {
    pub fn priority(self) -> u8 {
        match self {
            Self::Manual => 5,
            Self::Embedded | Self::Local => 4,
            Self::Amll => 3,
            Self::Provider => 2,
            Self::Online => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricTrackOverride {
    pub offset_ms: i32,
    pub source: LyricSourcePreference,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_selection: Option<LyricLayerSourceSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_selection: Option<LyricLayerSourceSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub romanization_selection: Option<LyricLayerSourceSelection>,
    pub original: Option<String>,
    pub translation: Option<String>,
    pub romanization: Option<String>,
    pub updated_at: String,
}

impl Default for LyricTrackOverride{
    fn default()->Self{Self{source:LyricSourcePreference::Auto,offset_ms:0,original_selection:None,translation_selection:None,romanization_selection:None,original:None,translation:None,romanization:None,updated_at:String::new()}}
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsManagementDocument {
    pub schema_version: u8,
    pub global_offset_ms: i32,
    pub show_original: bool,
    pub show_translation: bool,
    pub show_romanization: bool,
    pub tracks: HashMap<String, LyricTrackOverride>,
}

pub fn default_lyrics_management() -> LyricsManagementDocument {
    LyricsManagementDocument {
        schema_version: 1,
        global_offset_ms: 0,
        show_original: true,
        show_translation: true,
        show_romanization: false,
        tracks: HashMap::new(),
    }
}

pub const DEFAULT_LYRICS_MANAGEMENT: fn() -> LyricsManagementDocument = default_lyrics_management;

pub fn clamp_lyric_offset(value: i32) -> i32 {
    value.clamp(-MAX_LYRIC_OFFSET_MS, MAX_LYRIC_OFFSET_MS)
}

pub fn effective_lyric_offset_seconds(global_offset_ms: i32, track_offset_ms: i32) -> f64 {
    f64::from(clamp_lyric_offset(global_offset_ms) + clamp_lyric_offset(track_offset_ms)) / 1000.0
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedLyricsProjection {
    pub original: Option<String>,
    pub translation: Option<String>,
    pub romanization: Option<String>,
    pub original_source: Option<LyricSource>,
    pub translation_source: Option<LyricSource>,
    pub romanization_source: Option<LyricSource>,
}

fn layer_selection(
    override_doc: &LyricTrackOverride,
    explicit: Option<LyricLayerSourceSelection>,
) -> LyricLayerSourceSelection {
    if let Some(sel) = explicit {
        return sel;
    }
    if override_doc.source == LyricSourcePreference::Manual {
        LyricLayerSourceSelection::Manual
    } else {
        LyricLayerSourceSelection::Automatic
    }
}

pub fn project_managed_lyrics(
    automatic: ManagedLyricsProjection,
    track_override: Option<&LyricTrackOverride>,
) -> ManagedLyricsProjection {
    let Some(ov) = track_override else {
        return automatic;
    };
    let orig_sel = layer_selection(ov, ov.original_selection);
    let trans_sel = layer_selection(ov, ov.translation_selection);
    let roman_sel = layer_selection(ov, ov.romanization_selection);

    if orig_sel == LyricLayerSourceSelection::Automatic
        && trans_sel == LyricLayerSourceSelection::Automatic
        && roman_sel == LyricLayerSourceSelection::Automatic
    {
        return automatic;
    }

    ManagedLyricsProjection {
        original: if orig_sel == LyricLayerSourceSelection::Manual {
            Some(ov.original.clone().unwrap_or_default())
        } else {
            automatic.original
        },
        translation: if trans_sel == LyricLayerSourceSelection::Manual {
            ov.translation.clone()
        } else {
            automatic.translation
        },
        romanization: if roman_sel == LyricLayerSourceSelection::Manual {
            ov.romanization.clone()
        } else {
            automatic.romanization
        },
        original_source: if orig_sel == LyricLayerSourceSelection::Manual {
            Some(LyricSource::Manual)
        } else {
            automatic.original_source
        },
        translation_source: if trans_sel == LyricLayerSourceSelection::Manual {
            ov.translation.as_ref().map(|_| LyricSource::Manual)
        } else {
            automatic.translation_source
        },
        romanization_source: if roman_sel == LyricLayerSourceSelection::Manual {
            ov.romanization.as_ref().map(|_| LyricSource::Manual)
        } else {
            automatic.romanization_source
        },
    }
}

pub fn project_lyric_display(line: &LyricLine, doc: &LyricsManagementDocument) -> LyricLine {
    let voices = line.voices.as_ref().map(|list| {
        list.iter()
            .map(|v| {
                let mut cloned = v.clone();
                if !doc.show_original {
                    cloned.text = String::new();
                }
                if !doc.show_translation {
                    cloned.translation = None;
                    cloned.translation_words.clear();
                }
                if !doc.show_romanization {
                    cloned.romanization = None;
                    cloned.romanization_words.clear();
                }
                cloned
            })
            .collect()
    });
    LyricLine {
        time: line.time,
        end_time: line.end_time,
        text: if doc.show_original {
            line.text.clone()
        } else {
            String::new()
        },
        translation: if doc.show_translation {
            line.translation.clone()
        } else {
            None
        },
        romanization: if doc.show_romanization {
            line.romanization.clone()
        } else {
            None
        },
        timed: line.timed,
        words: line.words.clone(),
        row_key: line.row_key.clone(),
        voices,
    }
}

pub fn is_valid_lyrics_management_document(doc: &LyricsManagementDocument) -> bool {
    if doc.schema_version != 1 || doc.tracks.len() > MAX_MANAGED_LYRIC_TRACKS {
        return false;
    }
    doc.tracks.iter().all(|(id, ov)| {
        !id.is_empty()
            && id.len() <= 1024
            && ov
                .original
                .as_ref()
                .is_none_or(|s| s.len() <= MAX_LYRICS_BYTES)
            && ov
                .translation
                .as_ref()
                .is_none_or(|s| s.len() <= MAX_LYRICS_BYTES)
            && ov
                .romanization
                .as_ref()
                .is_none_or(|s| s.len() <= MAX_LYRICS_BYTES)
    })
}

pub fn validate_imported_lyrics(file_path: &Path, contents: &str) -> Result<String> {
    let ext = file_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "lrc" && ext != "txt" {
        return Err(MediaError::Lyrics(
            "Imported lyrics must be an .lrc or .txt file".into(),
        ));
    }
    if contents.len() > MAX_LYRICS_BYTES {
        return Err(MediaError::LimitExceeded(
            "Imported lyrics exceed the 1 MiB limit".into(),
        ));
    }

    let normalized = contents.strip_prefix('\u{FEFF}').unwrap_or(contents);
    if normalized.trim().is_empty() || normalized.contains('\0') || normalized.contains('\u{FFFD}')
    {
        return Err(MediaError::Lyrics(
            "Imported lyrics must be valid non-empty text".into(),
        ));
    }
    if ext == "lrc" {
        let lrc_marker = Regex::new(r"(?i)(?:\[\d{1,3}:\d{2}(?:[.:]\d{2,3})?\]|\[[a-z]+:)")
            .expect("valid regex");
        if !lrc_marker.is_match(normalized) {
            return Err(MediaError::Lyrics(
                "An .lrc import must contain an LRC timestamp or metadata tag".into(),
            ));
        }
    }
    Ok(normalized.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedLyricsFile {
    pub file_path: PathBuf,
    pub backup_path: Option<PathBuf>,
}

pub fn write_lyrics_atomically(file_path: &Path, contents: &str) -> Result<SavedLyricsFile> {
    let ext = file_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "lrc" {
        return Err(MediaError::Lyrics(
            "Lyrics must be saved with an .lrc extension".into(),
        ));
    }
    let normalized = validate_imported_lyrics(file_path, contents)?;

    let parent = file_path.parent().unwrap_or_else(|| Path::new(""));
    if !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent)?;
    }

    let backup_path = PathBuf::from(format!("{}.bak", file_path.display()));
    let file_name = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("lyrics.lrc");
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));
    let had_prev = file_path.exists();

    let result: Result<SavedLyricsFile> = (|| {
        if had_prev {
            fs::copy(file_path, &backup_path)?;
        }
        {
            let mut tmp = File::create(&tmp_path)?;
            tmp.write_all(normalized.as_bytes())?;
            tmp.sync_all()?;
        }
        if let Err(_rename_err) = fs::rename(&tmp_path, file_path) {
            if file_path.exists() {
                fs::remove_file(file_path)?;
            }
            fs::rename(&tmp_path, file_path)?;
        }
        Ok(SavedLyricsFile {
            file_path: file_path.to_path_buf(),
            backup_path: had_prev.then_some(backup_path.clone()),
        })
    })();

    if result.is_err() && had_prev && backup_path.exists() {
        let _ = fs::copy(&backup_path, file_path);
    }
    let _ = fs::remove_file(&tmp_path);
    result
}

pub fn load_local_lyrics(audio_path: &Path) -> Option<String> {
    read_sidecar(&audio_path.with_extension("lrc"))
        .or_else(|| read_audio_metadata(audio_path, false).ok()?.embedded_lyrics)
}

fn read_sidecar(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_LYRICS_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = decode_lyrics(&bytes).ok()?.text;
    (!text.trim().is_empty()).then_some(text)
}

pub fn load_local_companion_lyrics(audio_path: &Path, suffix: &str) -> Option<String> {
    let dir = audio_path.parent()?;
    let stem = audio_path.file_stem()?.to_str()?;
    read_sidecar(&dir.join(format!("{stem}{suffix}.lrc")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResolvedLyricsFailure {
    Local,
    Amll,
    Provider,
    Online,
}

#[derive(Debug, Clone, Default)]
pub struct ResolveLyricsInput {
    pub existing_lyrics: Option<String>,
    pub existing_lyrics_source: Option<LyricSource>,
    pub existing_translation: Option<String>,
    pub existing_translation_source: Option<LyricSource>,
    pub existing_romanization: Option<String>,
    pub existing_romanization_source: Option<LyricSource>,
    pub original_selection: Option<LyricLayerSourceSelection>,
    pub translation_selection: Option<LyricLayerSourceSelection>,
    pub romanization_selection: Option<LyricLayerSourceSelection>,
    pub local_lyrics: Option<String>,
    pub local_failed: bool,
    pub local_translation: Option<String>,
    pub local_romanization: Option<String>,
    pub amll_ttml: Option<String>,
    pub amll_failed: bool,
    pub provider_lyrics: Option<String>,
    pub provider_word_lyrics: Option<String>,
    pub provider_translation: Option<String>,
    pub provider_failed: bool,
    pub online_lyrics: Option<String>,
    pub online_translation: Option<String>,
    pub online_failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedLyrics {
    pub lyrics: Option<String>,
    pub translated_lyrics: Option<String>,
    pub romanized_lyrics: Option<String>,
    pub lyrics_source: Option<LyricSource>,
    pub translated_lyrics_source: Option<LyricSource>,
    pub romanized_lyrics_source: Option<LyricSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<ResolvedLyricsFailure>,
}

fn non_empty(val: Option<String>) -> Option<String> {
    val.filter(|s| !s.is_empty())
}

fn can_replace(current: Option<LyricSource>, candidate: LyricSource) -> bool {
    match current {
        None => true,
        Some(existing) => candidate.priority() > existing.priority(),
    }
}

/// Resolves original, translation, and romanization layers respecting explicit
/// user selection and automatic priority (`manual [5] > local/embedded [4] > amll [3] > provider [2] > online [1]`).
pub fn resolve_lyrics_with_sources(input: ResolveLyricsInput) -> ResolvedLyrics {
    let orig_sel = input
        .original_selection
        .unwrap_or(LyricLayerSourceSelection::Automatic);
    let trans_sel = input
        .translation_selection
        .unwrap_or(LyricLayerSourceSelection::Automatic);
    let roman_sel = input
        .romanization_selection
        .unwrap_or(LyricLayerSourceSelection::Automatic);

    let mut lyrics = non_empty(input.existing_lyrics);
    let mut lyrics_source = lyrics.as_ref().and(input.existing_lyrics_source);
    let mut translated = non_empty(input.existing_translation);
    let mut translated_source = translated.as_ref().and(input.existing_translation_source);
    let mut romanized = non_empty(input.existing_romanization);
    let mut romanized_source = romanized.as_ref().and(input.existing_romanization_source);

    let local_lyrics = non_empty(input.local_lyrics);
    if orig_sel == LyricLayerSourceSelection::Local {
        lyrics = local_lyrics;
        lyrics_source = lyrics.as_ref().map(|_| LyricSource::Local);
    } else if orig_sel == LyricLayerSourceSelection::Automatic
        && let Some(local) = local_lyrics
        && can_replace(lyrics_source, LyricSource::Local)
    {
        lyrics = Some(local);
        lyrics_source = Some(LyricSource::Local);
    }

    let local_trans = non_empty(input.local_translation);
    if let Some(lt) = local_trans
        && (translated.is_none() || trans_sel == LyricLayerSourceSelection::Local)
    {
        translated = Some(lt);
        translated_source = Some(LyricSource::Local);
    }

    let local_roman = non_empty(input.local_romanization);
    if roman_sel == LyricLayerSourceSelection::Local {
        romanized = local_roman;
        romanized_source = romanized.as_ref().map(|_| LyricSource::Local);
    } else if let Some(lr) = local_roman
        && romanized.is_none()
    {
        romanized = Some(lr);
        romanized_source = Some(LyricSource::Local);
    }

    let amll = non_empty(input.amll_ttml);
    let apply_amll = |l: &mut Option<String>,
                      ls: &mut Option<LyricSource>,
                      tr: &mut Option<String>,
                      trs: &mut Option<LyricSource>,
                      text: String| {
        *l = Some(text);
        *ls = Some(LyricSource::Amll);
        if trans_sel == LyricLayerSourceSelection::Amll
            || (trans_sel == LyricLayerSourceSelection::Automatic
                && matches!(
                    *trs,
                    Some(LyricSource::Provider) | Some(LyricSource::Online)
                ))
        {
            *tr = None;
            *trs = None;
        }
    };

    if (orig_sel == LyricLayerSourceSelection::Amll || trans_sel == LyricLayerSourceSelection::Amll)
        && let Some(text) = amll
    {
        apply_amll(
            &mut lyrics,
            &mut lyrics_source,
            &mut translated,
            &mut translated_source,
            text,
        );
    } else if orig_sel == LyricLayerSourceSelection::Amll {
        lyrics = None;
        lyrics_source = None;
    } else if orig_sel == LyricLayerSourceSelection::Automatic
        && let Some(text) = amll
        && can_replace(lyrics_source, LyricSource::Amll)
    {
        apply_amll(
            &mut lyrics,
            &mut lyrics_source,
            &mut translated,
            &mut translated_source,
            text,
        );
    }

    let provider_best =
        non_empty(input.provider_word_lyrics).or_else(|| non_empty(input.provider_lyrics));
    let provider_trans = non_empty(input.provider_translation);
    if orig_sel == LyricLayerSourceSelection::Provider {
        lyrics = provider_best;
        lyrics_source = lyrics.as_ref().map(|_| LyricSource::Provider);
    } else if orig_sel == LyricLayerSourceSelection::Automatic
        && let Some(best) = provider_best
        && can_replace(lyrics_source, LyricSource::Provider)
    {
        lyrics = Some(best);
        lyrics_source = Some(LyricSource::Provider);
    }

    if trans_sel == LyricLayerSourceSelection::Provider {
        translated = provider_trans;
        translated_source = translated.as_ref().map(|_| LyricSource::Provider);
    } else if trans_sel == LyricLayerSourceSelection::Local {
        if translated_source != Some(LyricSource::Local) {
            translated = None;
            translated_source = None;
        }
    } else if translated.is_none()
        && let Some(pt) = provider_trans
    {
        translated = Some(pt);
        translated_source = Some(LyricSource::Provider);
    }

    if lyrics.is_none() && orig_sel == LyricLayerSourceSelection::Automatic {
        if let Some(online) = non_empty(input.online_lyrics) {
            lyrics = Some(online);
            lyrics_source = Some(LyricSource::Online);
            if translated.is_none()
                && let Some(ot) = non_empty(input.online_translation)
            {
                translated = Some(ot);
                translated_source = Some(LyricSource::Online);
            }
        } else if input.online_failed {
            return ResolvedLyrics {
                lyrics,
                translated_lyrics: translated,
                romanized_lyrics: romanized,
                lyrics_source,
                translated_lyrics_source: translated_source,
                romanized_lyrics_source: romanized_source,
                failure: Some(ResolvedLyricsFailure::Online),
            };
        }
    }

    let failure = if lyrics.is_none() && translated.is_none() && romanized.is_none() {
        if input.amll_failed {
            Some(ResolvedLyricsFailure::Amll)
        } else if input.provider_failed {
            Some(ResolvedLyricsFailure::Provider)
        } else if input.local_failed {
            Some(ResolvedLyricsFailure::Local)
        } else {
            None
        }
    } else {
        None
    };

    ResolvedLyrics {
        lyrics,
        translated_lyrics: translated,
        romanized_lyrics: romanized,
        lyrics_source,
        translated_lyrics_source: translated_source,
        romanized_lyrics_source: romanized_source,
        failure,
    }
}
