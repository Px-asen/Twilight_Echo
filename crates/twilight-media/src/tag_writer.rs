//! Crash-safe audio tag mutation engine with `TagWriteJournal` v2, per-file
//! `.bak` staging, startup reverse-order rollback recovery, explicit undo,
//! strict input/cover validation, and `lofty` + DSD tag persistence.

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::id3::v2::Id3v2Tag;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, clear_json_file_artifacts, load_json_file_with_backup,
    try_clear_json_file_artifacts, write_json_value_atomic,
};
use crate::audio_formats::{
    read_dff_metadata, read_dsf_metadata, write_dff_id3v2_tag, write_dsf_id3v2_tag,
};
use crate::error::{MediaError, Result};

pub const MAX_TAG_MUTATION_ITEMS: usize = 1_000;
pub const MAX_TAG_TEXT_LENGTH: usize = 1_024;
pub const MAX_COMMENT_TEXT_LENGTH: usize = 4_096;
pub const MAX_SHORT_TAG_LENGTH: usize = 64;
pub const MAX_MULTI_VALUE_ITEMS: usize = 64;
pub const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_COVER_DIMENSION: u32 = 4_096;
pub const MAX_COVER_PIXELS: u64 = 16_777_216;
pub const TAG_WRITE_JOURNAL_FILE: &str = "tag-write-journal.json";
pub const TAG_WRITE_LAST_COMPLETED_JOURNAL_FILE: &str = "last-completed-journal.json";
pub const TAG_WRITE_JOURNAL_MAX_BYTES: usize = 2 * 1024 * 1024;

static BATCH_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", content = "value", rename_all = "camelCase")]
pub enum TagFieldUpdate<T> {
    #[default]
    Keep,
    Clear,
    Set(T),
}

impl<T> TagFieldUpdate<T> {
    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum TagCoverUpdate {
    #[default]
    Keep,
    Clear,
    Replace {
        data: Vec<u8>,
        #[serde(default)]
        mime_type: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagWriteInput {
    #[serde(default)]
    pub title: TagFieldUpdate<String>,
    #[serde(default)]
    pub artists: TagFieldUpdate<Vec<String>>,
    #[serde(default)]
    pub album: TagFieldUpdate<String>,
    #[serde(default)]
    pub album_artists: TagFieldUpdate<Vec<String>>,
    #[serde(default)]
    pub track_number: TagFieldUpdate<u32>,
    #[serde(default)]
    pub disc_number: TagFieldUpdate<u32>,
    #[serde(default)]
    pub year: TagFieldUpdate<u32>,
    #[serde(default)]
    pub genres: TagFieldUpdate<Vec<String>>,
    #[serde(default)]
    pub composer: TagFieldUpdate<String>,
    #[serde(default)]
    pub conductor: TagFieldUpdate<String>,
    #[serde(default)]
    pub comment: TagFieldUpdate<String>,
    #[serde(default)]
    pub bpm: TagFieldUpdate<f64>,
    #[serde(default)]
    pub initial_key: TagFieldUpdate<String>,
    #[serde(default)]
    pub isrc: TagFieldUpdate<String>,
    #[serde(default)]
    pub lyricist: TagFieldUpdate<String>,
    #[serde(default)]
    pub work: TagFieldUpdate<String>,
    #[serde(default)]
    pub movement: TagFieldUpdate<String>,
    #[serde(default)]
    pub disc_subtitle: TagFieldUpdate<String>,
    #[serde(default)]
    pub cover: TagCoverUpdate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagWriteItem {
    pub file_path: PathBuf,
    pub tags: TagWriteInput,
}

impl TagWriteInput {
    pub fn has_any_update(&self) -> bool {
        !self.title.is_keep()
            || !self.artists.is_keep()
            || !self.album.is_keep()
            || !self.album_artists.is_keep()
            || !self.track_number.is_keep()
            || !self.disc_number.is_keep()
            || !self.year.is_keep()
            || !self.genres.is_keep()
            || !self.composer.is_keep()
            || !self.conductor.is_keep()
            || !self.comment.is_keep()
            || !self.bpm.is_keep()
            || !self.initial_key.is_keep()
            || !self.isrc.is_keep()
            || !self.lyricist.is_keep()
            || !self.work.is_keep()
            || !self.movement.is_keep()
            || !self.disc_subtitle.is_keep()
            || !matches!(self.cover, TagCoverUpdate::Keep)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayGainTagWriteInput {
    #[serde(default)]
    pub replaygain_track_gain: TagFieldUpdate<String>,
    #[serde(default)]
    pub replaygain_track_peak: TagFieldUpdate<String>,
    #[serde(default)]
    pub replaygain_album_gain: TagFieldUpdate<String>,
    #[serde(default)]
    pub replaygain_album_peak: TagFieldUpdate<String>,
    #[serde(default)]
    pub r128_track_gain: TagFieldUpdate<String>,
    #[serde(default)]
    pub r128_album_gain: TagFieldUpdate<String>,
}

impl ReplayGainTagWriteInput {
    pub fn has_any_update(&self) -> bool {
        !self.replaygain_track_gain.is_keep()
            || !self.replaygain_track_peak.is_keep()
            || !self.replaygain_album_gain.is_keep()
            || !self.replaygain_album_peak.is_keep()
            || !self.r128_track_gain.is_keep()
            || !self.r128_album_gain.is_keep()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayGainTagWriteItem {
    pub file_path: PathBuf,
    pub tags: ReplayGainTagWriteInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagWriteJournalSummary {
    pub batch_id: String,
    pub state: TagWriteJournalState,
    pub started_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at_ms: Option<i64>,
    pub interrupted: bool,
    pub entry_count: usize,
    pub written_paths: Vec<PathBuf>,
    pub backup_available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TagWriteJournalState {
    Writing,
    Completed,
    RolledBack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TagWriteEntryStatus {
    Pending,
    BackedUp,
    Written,
    RolledBack,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagWriteJournalEntry {
    pub file_path: String,
    pub backup_path: String,
    pub status: TagWriteEntryStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagWriteJournal {
    pub version: u8,
    pub batch_id: String,
    pub state: TagWriteJournalState,
    pub created_at: String,
    pub updated_at: String,
    pub entries: Vec<TagWriteJournalEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TagOperationStatus {
    Success,
    RolledBack,
    NotAttempted,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagOperationResult {
    pub file_path: PathBuf,
    pub status: TagOperationStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagWriteBatchResult {
    pub batch_id: String,
    pub state: TagWriteJournalState,
    pub rolled_back: bool,
    pub results: Vec<TagOperationResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedCoverDimensions {
    pub mime_type: MimeType,
    pub width: u32,
    pub height: u32,
}

fn journal_options() -> JsonFileOptions<'static> {
    JsonFileOptions {
        label: "Tag write journal",
        max_bytes: TAG_WRITE_JOURNAL_MAX_BYTES,
    }
}

pub fn tag_journal_path(backup_root: &Path) -> PathBuf {
    backup_root.join(TAG_WRITE_JOURNAL_FILE)
}

pub fn tag_completed_journal_path(backup_root: &Path) -> PathBuf {
    backup_root.join(TAG_WRITE_LAST_COMPLETED_JOURNAL_FILE)
}

fn sha256_hex_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn legacy_tag_backup_path(backup_root: &Path, file_path: &Path) -> PathBuf {
    let encoded = URL_SAFE_NO_PAD.encode(file_path.to_string_lossy().as_bytes());
    backup_root.join(format!("{encoded}.bak"))
}

pub fn tag_backup_path(backup_root: &Path, file_path: &Path) -> PathBuf {
    let sha256_hex = sha256_hex_bytes(file_path.to_string_lossy().as_bytes());
    backup_root.join(format!("{sha256_hex}.bak"))
}

fn resolve_existing_backup_path(backup_root: &Path, file_path: &Path) -> Option<PathBuf> {
    let primary = tag_backup_path(backup_root, file_path);
    if primary.is_file() {
        return Some(primary);
    }
    let legacy = legacy_tag_backup_path(backup_root, file_path);
    if legacy != primary && legacy.is_file() {
        return Some(legacy);
    }
    None
}

fn normalized_target_path_key(file_path: &Path) -> String {
    let resolved = fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let raw = resolved.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let portable = crate::playlists::normalize_portable_library_path(stripped);
    if cfg!(windows) {
        portable.to_lowercase()
    } else {
        portable
    }
}

pub fn is_valid_tag_write_journal(journal: &TagWriteJournal) -> bool {
    journal.version == 2
        && !journal.batch_id.trim().is_empty()
        && !journal.entries.is_empty()
        && journal.entries.len() <= MAX_TAG_MUTATION_ITEMS
        && journal
            .entries
            .iter()
            .all(|e| !e.file_path.trim().is_empty() && !e.backup_path.trim().is_empty())
}

fn parse_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || &bytes[0..8] != &PNG_SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((width, height))
}

fn parse_jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut pos = 2usize;
    while pos + 1 < bytes.len() {
        while pos < bytes.len() && bytes[pos] != 0xFF {
            pos += 1;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        if marker == 0x00 || marker == 0x01 || (0xD0..=0xD9).contains(&marker) {
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            continue;
        }
        if pos + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > bytes.len() {
            break;
        }
        let is_sof = matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        );
        if is_sof && seg_len >= 7 && pos + 7 <= bytes.len() {
            let height = u32::from(u16::from_be_bytes([bytes[pos + 3], bytes[pos + 4]]));
            let width = u32::from(u16::from_be_bytes([bytes[pos + 5], bytes[pos + 6]]));
            return Some((width, height));
        }
        pos += seg_len;
    }
    None
}

pub fn validate_cover_image(
    data: &[u8],
    declared_mime: Option<&str>,
) -> Result<ValidatedCoverDimensions> {
    if data.is_empty() {
        return Err(MediaError::InvalidInput(
            "Cover image cannot be empty".into(),
        ));
    }
    if data.len() > MAX_COVER_BYTES {
        return Err(MediaError::LimitExceeded(
            "Cover image exceeds 8 MiB limit".into(),
        ));
    }

    let (mime_type, width, height) = if let Some((w, h)) = parse_png_dimensions(data) {
        if let Some(m) = declared_mime
            && !m.eq_ignore_ascii_case("image/png")
        {
            return Err(MediaError::InvalidInput(
                "Cover MIME type does not match PNG image header".into(),
            ));
        }
        (MimeType::Png, w, h)
    } else if let Some((w, h)) = parse_jpeg_dimensions(data) {
        if let Some(m) = declared_mime
            && !m.eq_ignore_ascii_case("image/jpeg")
            && !m.eq_ignore_ascii_case("image/jpg")
        {
            return Err(MediaError::InvalidInput(
                "Cover MIME type does not match JPEG image header".into(),
            ));
        }
        (MimeType::Jpeg, w, h)
    } else {
        return Err(MediaError::InvalidInput(
            "Cover image must be a valid PNG or JPEG".into(),
        ));
    };

    if width == 0
        || height == 0
        || width > MAX_COVER_DIMENSION
        || height > MAX_COVER_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_COVER_PIXELS
    {
        return Err(MediaError::LimitExceeded(format!(
            "Cover dimensions {width}x{height} exceed 4096x4096 / 16M pixel limit"
        )));
    }

    Ok(ValidatedCoverDimensions {
        mime_type,
        width,
        height,
    })
}

fn validate_text_update(
    field_name: &str,
    update: &TagFieldUpdate<String>,
    max_len: usize,
) -> Result<TagFieldUpdate<String>> {
    match update {
        TagFieldUpdate::Keep => Ok(TagFieldUpdate::Keep),
        TagFieldUpdate::Clear => Ok(TagFieldUpdate::Clear),
        TagFieldUpdate::Set(raw) => {
            if raw.contains('\0') {
                return Err(MediaError::InvalidInput(format!(
                    "{field_name} contains NUL byte"
                )));
            }
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(TagFieldUpdate::Clear);
            }
            if trimmed.chars().count() > max_len {
                return Err(MediaError::LimitExceeded(format!(
                    "{field_name} exceeds {max_len} characters"
                )));
            }
            Ok(TagFieldUpdate::Set(trimmed.to_string()))
        }
    }
}

fn validate_multi_value_update(
    field_name: &str,
    update: &TagFieldUpdate<Vec<String>>,
) -> Result<TagFieldUpdate<Vec<String>>> {
    match update {
        TagFieldUpdate::Keep => Ok(TagFieldUpdate::Keep),
        TagFieldUpdate::Clear => Ok(TagFieldUpdate::Clear),
        TagFieldUpdate::Set(values) => {
            if values.len() > MAX_MULTI_VALUE_ITEMS {
                return Err(MediaError::LimitExceeded(format!(
                    "{field_name} exceeds {MAX_MULTI_VALUE_ITEMS} items"
                )));
            }
            let mut normalized = Vec::new();
            for item in values {
                if item.contains('\0') {
                    return Err(MediaError::InvalidInput(format!(
                        "{field_name} contains NUL byte"
                    )));
                }
                for sub in item.split(';') {
                    let clean = sub.trim();
                    if clean.is_empty() {
                        continue;
                    }
                    if clean.chars().count() > MAX_TAG_TEXT_LENGTH {
                        return Err(MediaError::LimitExceeded(format!(
                            "{field_name} item exceeds {MAX_TAG_TEXT_LENGTH} characters"
                        )));
                    }
                    if !normalized
                        .iter()
                        .any(|existing: &String| existing.eq_ignore_ascii_case(clean))
                    {
                        normalized.push(clean.to_string());
                        if normalized.len() > MAX_MULTI_VALUE_ITEMS {
                            return Err(MediaError::LimitExceeded(format!(
                                "{field_name} exceeds {MAX_MULTI_VALUE_ITEMS} items"
                            )));
                        }
                    }
                }
            }
            if normalized.is_empty() {
                Ok(TagFieldUpdate::Clear)
            } else {
                Ok(TagFieldUpdate::Set(normalized))
            }
        }
    }
}

fn validate_int_range(
    field_name: &str,
    update: &TagFieldUpdate<u32>,
    min: u32,
    max: u32,
) -> Result<TagFieldUpdate<u32>> {
    match update {
        TagFieldUpdate::Keep => Ok(TagFieldUpdate::Keep),
        TagFieldUpdate::Clear => Ok(TagFieldUpdate::Clear),
        TagFieldUpdate::Set(v) => {
            if *v < min || *v > max {
                return Err(MediaError::InvalidInput(format!(
                    "{field_name} ({v}) must be within {min}..={max}"
                )));
            }
            Ok(TagFieldUpdate::Set(*v))
        }
    }
}

fn validate_bpm(update: &TagFieldUpdate<f64>) -> Result<TagFieldUpdate<f64>> {
    match update {
        TagFieldUpdate::Keep => Ok(TagFieldUpdate::Keep),
        TagFieldUpdate::Clear => Ok(TagFieldUpdate::Clear),
        TagFieldUpdate::Set(v) => {
            if !v.is_finite() || *v < 1.0 || *v > 999.0 {
                return Err(MediaError::InvalidInput(format!(
                    "bpm ({v}) must be finite within 1..=999"
                )));
            }
            let rounded = (*v * 100.0).round() / 100.0;
            Ok(TagFieldUpdate::Set(rounded))
        }
    }
}

pub fn validate_tag_write_input(input: &TagWriteInput) -> Result<TagWriteInput> {
    if let TagCoverUpdate::Replace { data, mime_type } = &input.cover {
        validate_cover_image(data, mime_type.as_deref())?;
    }

    Ok(TagWriteInput {
        title: validate_text_update("title", &input.title, MAX_TAG_TEXT_LENGTH)?,
        artists: validate_multi_value_update("artists", &input.artists)?,
        album: validate_text_update("album", &input.album, MAX_TAG_TEXT_LENGTH)?,
        album_artists: validate_multi_value_update("albumArtists", &input.album_artists)?,
        track_number: validate_int_range("trackNumber", &input.track_number, 1, 9999)?,
        disc_number: validate_int_range("discNumber", &input.disc_number, 1, 9999)?,
        year: validate_int_range("year", &input.year, 1, 9999)?,
        genres: validate_multi_value_update("genres", &input.genres)?,
        composer: validate_text_update("composer", &input.composer, MAX_TAG_TEXT_LENGTH)?,
        conductor: validate_text_update("conductor", &input.conductor, MAX_TAG_TEXT_LENGTH)?,
        comment: validate_text_update("comment", &input.comment, MAX_COMMENT_TEXT_LENGTH)?,
        bpm: validate_bpm(&input.bpm)?,
        initial_key: validate_text_update("initialKey", &input.initial_key, MAX_SHORT_TAG_LENGTH)?,
        isrc: validate_text_update("isrc", &input.isrc, MAX_SHORT_TAG_LENGTH)?,
        lyricist: validate_text_update("lyricist", &input.lyricist, MAX_TAG_TEXT_LENGTH)?,
        work: validate_text_update("work", &input.work, MAX_TAG_TEXT_LENGTH)?,
        movement: validate_text_update("movement", &input.movement, MAX_TAG_TEXT_LENGTH)?,
        disc_subtitle: validate_text_update(
            "discSubtitle",
            &input.disc_subtitle,
            MAX_TAG_TEXT_LENGTH,
        )?,
        cover: input.cover.clone(),
    })
}

fn set_or_clear_text(tag: &mut Tag, key: ItemKey, update: &TagFieldUpdate<String>) {
    match update {
        TagFieldUpdate::Keep => {}
        TagFieldUpdate::Clear => tag.remove_key(key),
        TagFieldUpdate::Set(v) => {
            tag.remove_key(key);
            let _ = tag.insert_text(key, v.clone());
        }
    }
}

fn mutate_lofty_tag(tag: &mut Tag, input: &TagWriteInput) -> Result<()> {
    set_or_clear_text(tag, ItemKey::TrackTitle, &input.title);
    set_or_clear_text(tag, ItemKey::AlbumTitle, &input.album);
    set_or_clear_text(tag, ItemKey::Composer, &input.composer);
    set_or_clear_text(tag, ItemKey::Conductor, &input.conductor);
    set_or_clear_text(tag, ItemKey::Comment, &input.comment);
    set_or_clear_text(tag, ItemKey::InitialKey, &input.initial_key);
    set_or_clear_text(tag, ItemKey::Isrc, &input.isrc);
    set_or_clear_text(tag, ItemKey::Lyricist, &input.lyricist);
    set_or_clear_text(tag, ItemKey::SetSubtitle, &input.disc_subtitle);
    set_or_clear_text(tag, ItemKey::Movement, &input.movement);

    match &input.work {
        TagFieldUpdate::Keep => {}
        TagFieldUpdate::Clear => {
            tag.remove_key(ItemKey::Work);
            tag.remove_key(ItemKey::ContentGroup);
        }
        TagFieldUpdate::Set(v) => {
            tag.remove_key(ItemKey::Work);
            tag.remove_key(ItemKey::ContentGroup);
            if !tag.insert_text(ItemKey::Work, v.clone()) {
                let _ = tag.insert_text(ItemKey::ContentGroup, v.clone());
            }
        }
    }

    match &input.artists {
        TagFieldUpdate::Keep => {}
        TagFieldUpdate::Clear => {
            tag.remove_key(ItemKey::TrackArtists);
            tag.remove_key(ItemKey::TrackArtist);
        }
        TagFieldUpdate::Set(list) => {
            tag.remove_key(ItemKey::TrackArtists);
            tag.remove_key(ItemKey::TrackArtist);
            let joined = list.join("; ");
            let _ = tag.insert_text(ItemKey::TrackArtist, joined);
            for item in list {
                let _ = tag.push(TagItem::new(
                    ItemKey::TrackArtists,
                    ItemValue::Text(item.clone()),
                ));
            }
        }
    }

    match &input.album_artists {
        TagFieldUpdate::Keep => {}
        TagFieldUpdate::Clear => {
            tag.remove_key(ItemKey::AlbumArtists);
            tag.remove_key(ItemKey::AlbumArtist);
        }
        TagFieldUpdate::Set(list) => {
            tag.remove_key(ItemKey::AlbumArtists);
            tag.remove_key(ItemKey::AlbumArtist);
            let joined = list.join("; ");
            let _ = tag.insert_text(ItemKey::AlbumArtist, joined);
            for item in list {
                let _ = tag.push(TagItem::new(
                    ItemKey::AlbumArtists,
                    ItemValue::Text(item.clone()),
                ));
            }
        }
    }

    match &input.genres {
        TagFieldUpdate::Keep => {}
        TagFieldUpdate::Clear => tag.remove_key(ItemKey::Genre),
        TagFieldUpdate::Set(list) => {
            tag.remove_key(ItemKey::Genre);
            if tag.tag_type() == TagType::RiffInfo {
                let _ = tag.insert_text(ItemKey::Genre, list.join("; "));
            } else {
                for item in list {
                    let _ = tag.push(TagItem::new(ItemKey::Genre, ItemValue::Text(item.clone())));
                }
            }
        }
    }

    match &input.track_number {
        TagFieldUpdate::Keep => {}
        TagFieldUpdate::Clear => tag.remove_key(ItemKey::TrackNumber),
        TagFieldUpdate::Set(v) => {
            tag.remove_key(ItemKey::TrackNumber);
            let _ = tag.insert_text(ItemKey::TrackNumber, v.to_string());
        }
    }

    match &input.disc_number {
        TagFieldUpdate::Keep => {}
        TagFieldUpdate::Clear => tag.remove_key(ItemKey::DiscNumber),
        TagFieldUpdate::Set(v) => {
            tag.remove_key(ItemKey::DiscNumber);
            let _ = tag.insert_text(ItemKey::DiscNumber, v.to_string());
        }
    }

    match &input.year {
        TagFieldUpdate::Keep => {}
        TagFieldUpdate::Clear => {
            tag.remove_key(ItemKey::Year);
            tag.remove_key(ItemKey::RecordingDate);
            tag.remove_key(ItemKey::ReleaseDate);
        }
        TagFieldUpdate::Set(v) => {
            tag.remove_key(ItemKey::Year);
            tag.remove_key(ItemKey::RecordingDate);
            tag.remove_key(ItemKey::ReleaseDate);
            let ys = format!("{v:04}");
            let _ = tag.insert_text(ItemKey::RecordingDate, ys.clone());
            let _ = tag.insert_text(ItemKey::Year, ys);
        }
    }

    match &input.bpm {
        TagFieldUpdate::Keep => {}
        TagFieldUpdate::Clear => {
            tag.remove_key(ItemKey::Bpm);
            tag.remove_key(ItemKey::IntegerBpm);
        }
        TagFieldUpdate::Set(v) => {
            tag.remove_key(ItemKey::Bpm);
            tag.remove_key(ItemKey::IntegerBpm);
            let formatted = if (v - v.round()).abs() < 1e-6 {
                format!("{}", v.round() as u32)
            } else {
                format!("{v:.2}")
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_string()
            };
            if !tag.insert_text(ItemKey::Bpm, formatted) {
                let rounded = (v.round() as u32).clamp(1, 999);
                let _ = tag.insert_text(ItemKey::IntegerBpm, rounded.to_string());
            }
        }
    }

    match &input.cover {
        TagCoverUpdate::Keep => {}
        TagCoverUpdate::Clear => {
            tag.remove_picture_type(PictureType::CoverFront);
        }
        TagCoverUpdate::Replace { data, mime_type } => {
            let info = validate_cover_image(data, mime_type.as_deref())?;
            tag.remove_picture_type(PictureType::CoverFront);
            let picture = Picture::unchecked(data.clone())
                .pic_type(PictureType::CoverFront)
                .mime_type(info.mime_type)
                .build();
            tag.push_picture(picture);
        }
    }

    Ok(())
}

fn validate_replaygain_gain(
    field_name: &str,
    update: &TagFieldUpdate<String>,
) -> Result<TagFieldUpdate<String>> {
    match validate_text_update(field_name, update, MAX_SHORT_TAG_LENGTH)? {
        TagFieldUpdate::Keep => Ok(TagFieldUpdate::Keep),
        TagFieldUpdate::Clear => Ok(TagFieldUpdate::Clear),
        TagFieldUpdate::Set(val) => {
            let num_part = val
                .strip_suffix("dB")
                .or_else(|| val.strip_suffix("db"))
                .or_else(|| val.strip_suffix("DB"))
                .or_else(|| val.strip_suffix("Db"))
                .unwrap_or(&val)
                .trim();
            let parsed = num_part.parse::<f64>().map_err(|_| {
                MediaError::InvalidInput(format!(
                    "{field_name} ({val}) must be a finite dB gain string"
                ))
            })?;
            if !parsed.is_finite() || parsed.abs() > 120.0 {
                return Err(MediaError::InvalidInput(format!(
                    "{field_name} ({val}) must be finite within -120..=120 dB"
                )));
            }
            Ok(TagFieldUpdate::Set(val))
        }
    }
}

fn validate_replaygain_peak(
    field_name: &str,
    update: &TagFieldUpdate<String>,
) -> Result<TagFieldUpdate<String>> {
    match validate_text_update(field_name, update, MAX_SHORT_TAG_LENGTH)? {
        TagFieldUpdate::Keep => Ok(TagFieldUpdate::Keep),
        TagFieldUpdate::Clear => Ok(TagFieldUpdate::Clear),
        TagFieldUpdate::Set(val) => {
            let parsed = val.parse::<f64>().map_err(|_| {
                MediaError::InvalidInput(format!(
                    "{field_name} ({val}) must be a finite peak value"
                ))
            })?;
            if !parsed.is_finite() || !(0.0..=100.0).contains(&parsed) {
                return Err(MediaError::InvalidInput(format!(
                    "{field_name} ({val}) must be finite within 0..=100"
                )));
            }
            Ok(TagFieldUpdate::Set(val))
        }
    }
}

fn validate_r128_gain(
    field_name: &str,
    update: &TagFieldUpdate<String>,
) -> Result<TagFieldUpdate<String>> {
    match validate_text_update(field_name, update, MAX_SHORT_TAG_LENGTH)? {
        TagFieldUpdate::Keep => Ok(TagFieldUpdate::Keep),
        TagFieldUpdate::Clear => Ok(TagFieldUpdate::Clear),
        TagFieldUpdate::Set(val) => {
            val.parse::<i16>().map_err(|_| {
                MediaError::InvalidInput(format!(
                    "{field_name} ({val}) must be a signed 16-bit Q7.8 integer string"
                ))
            })?;
            Ok(TagFieldUpdate::Set(val))
        }
    }
}

pub fn validate_replaygain_tag_write_input(
    input: &ReplayGainTagWriteInput,
) -> Result<ReplayGainTagWriteInput> {
    Ok(ReplayGainTagWriteInput {
        replaygain_track_gain: validate_replaygain_gain(
            "replaygainTrackGain",
            &input.replaygain_track_gain,
        )?,
        replaygain_track_peak: validate_replaygain_peak(
            "replaygainTrackPeak",
            &input.replaygain_track_peak,
        )?,
        replaygain_album_gain: validate_replaygain_gain(
            "replaygainAlbumGain",
            &input.replaygain_album_gain,
        )?,
        replaygain_album_peak: validate_replaygain_peak(
            "replaygainAlbumPeak",
            &input.replaygain_album_peak,
        )?,
        r128_track_gain: validate_r128_gain("r128TrackGain", &input.r128_track_gain)?,
        r128_album_gain: validate_r128_gain("r128AlbumGain", &input.r128_album_gain)?,
    })
}

fn mutate_lofty_replaygain_tag(tag: &mut Tag, input: &ReplayGainTagWriteInput) -> Result<()> {
    set_or_clear_text(
        tag,
        ItemKey::ReplayGainTrackGain,
        &input.replaygain_track_gain,
    );
    set_or_clear_text(
        tag,
        ItemKey::ReplayGainTrackPeak,
        &input.replaygain_track_peak,
    );
    set_or_clear_text(
        tag,
        ItemKey::ReplayGainAlbumGain,
        &input.replaygain_album_gain,
    );
    set_or_clear_text(
        tag,
        ItemKey::ReplayGainAlbumPeak,
        &input.replaygain_album_peak,
    );
    set_or_clear_text(tag, ItemKey::R128TrackGain, &input.r128_track_gain);
    set_or_clear_text(tag, ItemKey::R128AlbumGain, &input.r128_album_gain);
    Ok(())
}

/// Secondary tags (RIFF INFO beside a WAV's ID3v2, ID3v1/APE beside an MP3's ID3v2)
/// describe the same fields. Mirror the edit into them so a stale copy cannot
/// resurface on the next scan. ID3v1 stores Latin-1 only: a value it cannot hold
/// clears the stale field instead of being written back as "???".
fn mirror_lofty_tag(tag: &mut Tag, input: &TagWriteInput) -> Result<()> {
    let mut input = TagWriteInput { cover: TagCoverUpdate::Keep, ..input.clone() };
    if tag.tag_type() == TagType::Id3v1 {
        fn latin1(value: &str) -> bool {
            value.chars().all(|c| u32::from(c) <= 0xFF)
        }
        fn text(update: &mut TagFieldUpdate<String>) {
            if matches!(update, TagFieldUpdate::Set(v) if !latin1(v)) {
                *update = TagFieldUpdate::Clear;
            }
        }
        fn list(update: &mut TagFieldUpdate<Vec<String>>) {
            if matches!(update, TagFieldUpdate::Set(v) if !v.iter().all(|s| latin1(s))) {
                *update = TagFieldUpdate::Clear;
            }
        }
        for field in [
            &mut input.title, &mut input.album, &mut input.composer, &mut input.conductor,
            &mut input.comment, &mut input.initial_key, &mut input.isrc, &mut input.lyricist,
            &mut input.work, &mut input.movement, &mut input.disc_subtitle,
        ] {
            text(field);
        }
        for field in [&mut input.artists, &mut input.album_artists, &mut input.genres] {
            list(field);
        }
    }
    mutate_lofty_tag(tag, &input)
}

fn write_tag_mutation_direct<F>(file_path: &Path, mutate: F) -> Result<()>
where
    F: FnOnce(&mut Tag) -> Result<()>,
{
    write_tag_mutation_mirrored(file_path, mutate, |_| Ok(()))
}

fn write_tag_mutation_mirrored<F, M>(file_path: &Path, mutate: F, mut mirror: M) -> Result<()>
where
    F: FnOnce(&mut Tag) -> Result<()>,
    M: FnMut(&mut Tag) -> Result<()>,
{
    let ext = file_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "dsf" {
        let info = read_dsf_metadata(file_path)?.ok_or_else(|| MediaError::Tag {
            path: file_path.to_path_buf(),
            message: "Invalid DSF file".into(),
        })?;
        let mut tag = info
            .id3v2_tag
            .map(Tag::from)
            .unwrap_or_else(|| Tag::new(TagType::Id3v2));
        mutate(&mut tag)?;
        let id3v2 = Id3v2Tag::from(tag);
        return write_dsf_id3v2_tag(file_path, &id3v2);
    }

    if ext == "dff" {
        let info = read_dff_metadata(file_path)?.ok_or_else(|| MediaError::Tag {
            path: file_path.to_path_buf(),
            message: "Invalid DFF file".into(),
        })?;
        let mut tag = info
            .id3v2_tag
            .map(Tag::from)
            .unwrap_or_else(|| Tag::new(TagType::Id3v2));
        mutate(&mut tag)?;
        let id3v2 = Id3v2Tag::from(tag);
        return write_dff_id3v2_tag(file_path, &id3v2);
    }

    let mut tagged_file = Probe::open(file_path)
        .map_err(|e| MediaError::Tag {
            path: file_path.to_path_buf(),
            message: e.to_string(),
        })?
        .guess_file_type()
        .map_err(|e| MediaError::Tag {
            path: file_path.to_path_buf(),
            message: e.to_string(),
        })?
        .read()
        .map_err(|e| MediaError::Tag {
            path: file_path.to_path_buf(),
            message: e.to_string(),
        })?;

    let primary_type = tagged_file.primary_tag_type();
    if tagged_file.tag(primary_type).is_none() {
        tagged_file.insert_tag(Tag::new(primary_type));
    }
    let tag = tagged_file
        .tag_mut(primary_type)
        .ok_or_else(|| MediaError::TagWrite("Unable to acquire writable audio tag".into()))?;
    mutate(tag)?;
    let secondary: Vec<TagType> = tagged_file
        .tags()
        .iter()
        .map(Tag::tag_type)
        .filter(|kind| *kind != primary_type)
        .collect();
    for kind in secondary {
        if let Some(tag) = tagged_file.tag_mut(kind) {
            mirror(tag)?;
        }
    }

    let store_ids = if tagged_file.file_type() == lofty::file::FileType::Mp4 {
        crate::mp4_store_ids::read_path(file_path)
    } else {
        Vec::new()
    };
    tagged_file
        .save_to_path(file_path, WriteOptions::default())
        .map_err(|e| MediaError::Tag {
            path: file_path.to_path_buf(),
            message: e.to_string(),
        })?;
    crate::mp4_store_ids::restore_dropped(file_path, &store_ids)
}

pub fn write_tags_direct(file_path: &Path, input: &TagWriteInput) -> Result<()> {
    let validated = validate_tag_write_input(input)?;
    write_tag_mutation_mirrored(
        file_path,
        |tag| mutate_lofty_tag(tag, &validated),
        |tag| mirror_lofty_tag(tag, &validated),
    )
}

/// Tag a private download staging copy. Keep the original recording's artwork
/// when it already has pictures; only write the supplied, validated cover into an empty tag.
pub fn write_download_tags_direct(file_path: &Path, input: &TagWriteInput, lyrics: Option<&str>, had_cover: bool) -> Result<bool> {
    let validated = validate_tag_write_input(input)?;
    let mut contains_cover = had_cover;
    write_tag_mutation_direct(file_path, |tag| {
        let mut update = validated.clone();
        if had_cover || !tag.pictures().is_empty() { update.cover = TagCoverUpdate::Keep; }
        mutate_lofty_tag(tag, &update)?;
        if let Some(text) = lyrics { tag.insert_text(ItemKey::Lyrics, text.to_owned()); }
        contains_cover |= !tag.pictures().is_empty();
        Ok(())
    })?;
    Ok(contains_cover)
}

pub fn write_replaygain_tags_direct(
    file_path: &Path,
    input: &ReplayGainTagWriteInput,
) -> Result<()> {
    let validated = validate_replaygain_tag_write_input(input)?;
    write_tag_mutation_direct(file_path, |tag| {
        mutate_lofty_replaygain_tag(tag, &validated)
    })
}

fn copy_file_synced(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut source = File::open(src)?;
    let mut file = File::create(dst)?;
    std::io::copy(&mut source, &mut file)?;
    file.sync_all()?;
    Ok(())
}

fn new_batch_id_for_paths(paths: &[PathBuf]) -> String {
    let seq = BATCH_COUNTER.fetch_add(1, Ordering::Relaxed);
    let now = Utc::now().to_rfc3339();
    let mut hasher = Sha256::new();
    hasher.update(now.as_bytes());
    hasher.update(seq.to_le_bytes());
    for path in paths {
        hasher.update(path.to_string_lossy().as_bytes());
    }
    let digest = hasher.finalize();
    URL_SAFE_NO_PAD.encode(&digest[..12])
}

fn persist_journal(backup_root: &Path, journal: &TagWriteJournal) -> Result<()> {
    let path = tag_journal_path(backup_root);
    write_json_value_atomic(
        &path,
        journal,
        journal_options(),
        is_valid_tag_write_journal,
    )
}

fn persist_completed_journal(backup_root: &Path, journal: &TagWriteJournal) -> Result<()> {
    let path = tag_completed_journal_path(backup_root);
    write_json_value_atomic(
        &path,
        journal,
        journal_options(),
        is_valid_tag_write_journal,
    )
}

fn parse_rfc3339_ms(raw: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

fn summarize_journal(journal: &TagWriteJournal) -> TagWriteJournalSummary {
    let interrupted = journal.state == TagWriteJournalState::Writing;
    let started_at_ms = parse_rfc3339_ms(&journal.created_at);
    let completed_at_ms = (journal.state == TagWriteJournalState::Completed)
        .then(|| parse_rfc3339_ms(&journal.updated_at));
    let relevant_entries: Vec<&TagWriteJournalEntry> = journal
        .entries
        .iter()
        .filter(|entry| {
            if interrupted {
                matches!(
                    entry.status,
                    TagWriteEntryStatus::Written | TagWriteEntryStatus::BackedUp | TagWriteEntryStatus::Failed
                )
            } else {
                entry.status == TagWriteEntryStatus::Written
            }
        })
        .collect();
    let written_paths: Vec<PathBuf> = relevant_entries
        .iter()
        .map(|entry| PathBuf::from(&entry.file_path))
        .collect();
    let backup_available = !relevant_entries.is_empty()
        && relevant_entries
            .iter()
            .all(|entry| Path::new(&entry.backup_path).is_file());

    TagWriteJournalSummary {
        batch_id: journal.batch_id.clone(),
        state: journal.state,
        started_at_ms,
        completed_at_ms,
        interrupted,
        entry_count: journal.entries.len(),
        written_paths,
        backup_available,
    }
}

fn load_journal_if_present(path: &Path) -> Result<Option<TagWriteJournal>> {
    match load_json_file_with_backup(path, journal_options(), is_valid_tag_write_journal)? {
        JsonFileLoadResult::Missing => Ok(None),
        JsonFileLoadResult::Loaded(j) | JsonFileLoadResult::Recovered { value: j, .. } => Ok(Some(j)),
    }
}

fn rollback_journal_entries(backup_root: &Path, journal: &mut TagWriteJournal) {
    for entry in journal.entries.iter_mut().rev() {
        if !matches!(
            entry.status,
            TagWriteEntryStatus::Written
                | TagWriteEntryStatus::BackedUp
                | TagWriteEntryStatus::Failed
        ) {
            continue;
        }
        let backup = Path::new(&entry.backup_path);
        let target = Path::new(&entry.file_path);
        if !backup.exists() {
            entry.status = TagWriteEntryStatus::Failed;
            if entry.error.is_none() {
                entry.error = Some("Backup file is missing during rollback".into());
            }
            continue;
        }
        match copy_file_synced(backup, target) {
            Ok(()) => {
                entry.status = TagWriteEntryStatus::RolledBack;
            }
            Err(err) => {
                entry.status = TagWriteEntryStatus::Failed;
                entry.error = Some(match entry.error.take() {
                    Some(prev) => format!("{prev}; rollback failed: {err}"),
                    None => format!("Rollback failed: {err}"),
                });
            }
        }
    }
    // Targets whose copy-back failed still need the original backup on the next recovery.
    journal.state = if journal.entries.iter().any(|e| e.status == TagWriteEntryStatus::Failed) {
        TagWriteJournalState::Writing
    } else {
        TagWriteJournalState::RolledBack
    };
    journal.updated_at = Utc::now().to_rfc3339();
    let _ = persist_journal(backup_root, journal);
}

fn results_from_journal(journal: &TagWriteJournal) -> Vec<TagOperationResult> {
    journal
        .entries
        .iter()
        .map(|entry| {
            let file_path = PathBuf::from(&entry.file_path);
            match entry.status {
                TagWriteEntryStatus::Written => TagOperationResult {
                    file_path,
                    status: TagOperationStatus::Success,
                    message: None,
                },
                TagWriteEntryStatus::RolledBack => TagOperationResult {
                    file_path,
                    status: TagOperationStatus::RolledBack,
                    message: entry.error.clone(),
                },
                TagWriteEntryStatus::Pending if entry.error.is_some() => TagOperationResult {
                    file_path,
                    status: TagOperationStatus::Failed,
                    message: entry.error.clone(),
                },
                TagWriteEntryStatus::Pending => TagOperationResult {
                    file_path,
                    status: TagOperationStatus::NotAttempted,
                    message: Some("Write was not attempted".into()),
                },
                TagWriteEntryStatus::BackedUp => TagOperationResult {
                    file_path,
                    status: TagOperationStatus::Failed,
                    message: Some("Backup exists and requires journal recovery".into()),
                },
                TagWriteEntryStatus::Failed => TagOperationResult {
                    file_path,
                    status: TagOperationStatus::Failed,
                    message: entry
                        .error
                        .clone()
                        .or_else(|| Some("Tag write failed".into())),
                },
            }
        })
        .collect()
}

fn run_batch_with_rollback<T, FWrite>(
    backup_root: &Path,
    validated_items: &[(PathBuf, T)],
    write_direct: FWrite,
) -> Result<TagWriteBatchResult>
where
    FWrite: Fn(&Path, &T) -> Result<()>,
{
    let mut seen_targets = HashSet::with_capacity(validated_items.len());
    for (file_path, _) in validated_items {
        let key = normalized_target_path_key(file_path);
        if !seen_targets.insert(key) {
            return Err(MediaError::InvalidInput(format!(
                "Duplicate target file path in tag batch: {}",
                file_path.display()
            )));
        }
    }

    fs::create_dir_all(backup_root)?;
    let journal_path = tag_journal_path(backup_root);
    if let Some(existing) = load_journal_if_present(&journal_path)?
        && existing.state == TagWriteJournalState::Writing
    {
        return Err(MediaError::TagWrite(
            "Interrupted tag write batch requires startup recovery before starting a new batch"
                .into(),
        ));
    }

    // Once a new validated batch begins mutating `.bak` snapshots, invalidate any
    // previous completed journal so a failed/rolled-back batch cannot expose stale snapshots.
    clear_json_file_artifacts(&tag_completed_journal_path(backup_root));

    let now = Utc::now().to_rfc3339();
    let paths: Vec<PathBuf> = validated_items.iter().map(|(p, _)| p.clone()).collect();
    let entries = validated_items
        .iter()
        .map(|(file_path, _)| TagWriteJournalEntry {
            file_path: file_path.to_string_lossy().to_string(),
            backup_path: tag_backup_path(backup_root, file_path)
                .to_string_lossy()
                .to_string(),
            status: TagWriteEntryStatus::Pending,
            error: None,
        })
        .collect();

    let mut journal = TagWriteJournal {
        version: 2,
        batch_id: new_batch_id_for_paths(&paths),
        state: TagWriteJournalState::Writing,
        created_at: now.clone(),
        updated_at: now,
        entries,
    };
    persist_journal(backup_root, &journal)?;

    for (idx, (file_path, payload)) in validated_items.iter().enumerate() {
        let backup = PathBuf::from(&journal.entries[idx].backup_path);
        let prepared = File::options().write(true).open(file_path)
            .map_err(|e| format!("Cannot write file: {e}"))
            .and_then(|_| copy_file_synced(file_path, &backup).map_err(|e| format!("Failed to create backup: {e}")));
        if let Err(err) = prepared {
            // No write began for this target: a previous or partial backup must never
            // be copied onto an untouched music file. Keep the entry pending for recovery.
            journal.entries[idx].error = Some(err);
            rollback_journal_entries(backup_root, &mut journal);
            return Ok(TagWriteBatchResult {
                batch_id: journal.batch_id.clone(),
                state: journal.state,
                rolled_back: true,
                results: results_from_journal(&journal),
            });
        }
        journal.entries[idx].status = TagWriteEntryStatus::BackedUp;
        journal.updated_at = Utc::now().to_rfc3339();
        persist_journal(backup_root, &journal)?;

        if let Err(err) = write_direct(file_path, payload) {
            journal.entries[idx].status = TagWriteEntryStatus::Failed;
            journal.entries[idx].error = Some(err.to_string());
            rollback_journal_entries(backup_root, &mut journal);
            return Ok(TagWriteBatchResult {
                batch_id: journal.batch_id.clone(),
                state: journal.state,
                rolled_back: true,
                results: results_from_journal(&journal),
            });
        }
        journal.entries[idx].status = TagWriteEntryStatus::Written;
        journal.updated_at = Utc::now().to_rfc3339();
        persist_journal(backup_root, &journal)?;
    }

    journal.state = TagWriteJournalState::Completed;
    journal.updated_at = Utc::now().to_rfc3339();
    persist_journal(backup_root, &journal)?;
    persist_completed_journal(backup_root, &journal)?;

    Ok(TagWriteBatchResult {
        batch_id: journal.batch_id.clone(),
        state: journal.state,
        rolled_back: false,
        results: results_from_journal(&journal),
    })
}

fn validate_batch_target_path(file_path: &Path) -> Result<()> {
    if file_path.as_os_str().is_empty() {
        return Err(MediaError::InvalidInput(
            "Tag target filePath is empty".into(),
        ));
    }
    if !file_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "Tag target does not exist: {}",
            file_path.display()
        )));
    }
    Ok(())
}

pub fn write_tags_batch_with_rollback(
    backup_root: &Path,
    items: &[TagWriteItem],
) -> Result<TagWriteBatchResult> {
    if items.is_empty() || items.len() > MAX_TAG_MUTATION_ITEMS {
        return Err(MediaError::InvalidInput(format!(
            "Tag batch size must be within 1..={MAX_TAG_MUTATION_ITEMS}"
        )));
    }

    let mut validated_items = Vec::with_capacity(items.len());
    for item in items {
        validate_batch_target_path(&item.file_path)?;
        validated_items.push((item.file_path.clone(), validate_tag_write_input(&item.tags)?));
    }

    run_batch_with_rollback(backup_root, &validated_items, |path, tags| {
        write_tag_mutation_mirrored(
            path,
            |tag| mutate_lofty_tag(tag, tags),
            |tag| mirror_lofty_tag(tag, tags),
        )
    })
}

pub fn write_replaygain_tags_batch_with_rollback(
    backup_root: &Path,
    items: &[ReplayGainTagWriteItem],
) -> Result<TagWriteBatchResult> {
    if items.is_empty() || items.len() > MAX_TAG_MUTATION_ITEMS {
        return Err(MediaError::InvalidInput(format!(
            "Tag batch size must be within 1..={MAX_TAG_MUTATION_ITEMS}"
        )));
    }

    let mut validated_items = Vec::with_capacity(items.len());
    for item in items {
        validate_batch_target_path(&item.file_path)?;
        validated_items.push((
            item.file_path.clone(),
            validate_replaygain_tag_write_input(&item.tags)?,
        ));
    }

    run_batch_with_rollback(backup_root, &validated_items, |path, tags| {
        write_tag_mutation_direct(path, |tag| mutate_lofty_replaygain_tag(tag, tags))
    })
}

pub fn recover_interrupted_tag_writes(backup_root: &Path) -> Result<Option<TagWriteBatchResult>> {
    let journal_path = tag_journal_path(backup_root);
    let Some(mut journal) = load_journal_if_present(&journal_path)? else {
        return Ok(None);
    };

    if journal.state != TagWriteJournalState::Writing {
        return Ok(None);
    }

    rollback_journal_entries(backup_root, &mut journal);
    Ok(Some(TagWriteBatchResult {
        batch_id: journal.batch_id.clone(),
        state: journal.state,
        rolled_back: true,
        results: results_from_journal(&journal),
    }))
}

pub fn read_tag_write_journal(backup_root: &Path) -> Result<Option<TagWriteJournalSummary>> {
    let active_path = tag_journal_path(backup_root);
    let active = load_journal_if_present(&active_path)?;
    if let Some(ref journal) = active
        && journal.state == TagWriteJournalState::Writing
    {
        return Ok(Some(summarize_journal(journal)));
    }

    let completed_path = tag_completed_journal_path(backup_root);
    if let Some(completed) = load_journal_if_present(&completed_path)?
        && completed.state == TagWriteJournalState::Completed
    {
        return Ok(Some(summarize_journal(&completed)));
    }

    if let Some(journal) = active
        && journal.state == TagWriteJournalState::Completed
    {
        return Ok(Some(summarize_journal(&journal)));
    }

    Ok(None)
}

pub fn restore_last_batch_from_journal(backup_root: &Path) -> Result<Vec<TagOperationResult>> {
    let active_path = tag_journal_path(backup_root);
    let active = load_journal_if_present(&active_path)?;
    if let Some(ref journal) = active
        && journal.state == TagWriteJournalState::Writing
    {
        return Err(MediaError::TagWrite(
            "Interrupted tag write batch requires startup recovery before restoring last completed batch"
                .into(),
        ));
    }

    let completed_path = tag_completed_journal_path(backup_root);
    let completed = match load_journal_if_present(&completed_path)? {
        Some(j) if j.state == TagWriteJournalState::Completed => Some(j),
        _ => active.filter(|j| j.state == TagWriteJournalState::Completed),
    };

    let Some(journal) = completed else {
        return Ok(Vec::new());
    };

    let written_paths: Vec<PathBuf> = journal
        .entries
        .iter()
        .filter(|entry| entry.status == TagWriteEntryStatus::Written)
        .map(|entry| PathBuf::from(&entry.file_path))
        .collect();

    if written_paths.is_empty() {
        try_clear_json_file_artifacts(&completed_path)?;
        try_clear_json_file_artifacts(&active_path)?;
        return Ok(Vec::new());
    }

    let results = restore_tags_from_backup(backup_root, &written_paths)?;
    let all_restored = results
        .iter()
        .all(|res| res.status == TagOperationStatus::RolledBack);
    if all_restored {
        try_clear_json_file_artifacts(&completed_path)?;
        try_clear_json_file_artifacts(&active_path)?;
        for entry in &journal.entries {
            if entry.status == TagWriteEntryStatus::Written {
                let recorded = Path::new(&entry.backup_path);
                if recorded.is_file() {
                    let _ = fs::remove_file(recorded);
                }
            }
        }
        for path in &written_paths {
            let primary = tag_backup_path(backup_root, path);
            let _ = fs::remove_file(primary);
            let legacy = legacy_tag_backup_path(backup_root, path);
            if legacy.is_file() {
                let _ = fs::remove_file(legacy);
            }
        }
    }

    Ok(results)
}

pub fn restore_tags_from_backup(
    backup_root: &Path,
    file_paths: &[PathBuf],
) -> Result<Vec<TagOperationResult>> {
    if file_paths.len() > MAX_TAG_MUTATION_ITEMS {
        return Err(MediaError::LimitExceeded(format!(
            "Restore batch exceeds {MAX_TAG_MUTATION_ITEMS} items"
        )));
    }
    let mut out = Vec::with_capacity(file_paths.len());
    for file_path in file_paths {
        let Some(backup) = resolve_existing_backup_path(backup_root, file_path) else {
            out.push(TagOperationResult {
                file_path: file_path.clone(),
                status: TagOperationStatus::Failed,
                message: Some("No backup exists for file".into()),
            });
            continue;
        };
        match copy_file_synced(&backup, file_path) {
            Ok(()) => out.push(TagOperationResult {
                file_path: file_path.clone(),
                status: TagOperationStatus::RolledBack,
                message: None,
            }),
            Err(err) => out.push(TagOperationResult {
                file_path: file_path.clone(),
                status: TagOperationStatus::Failed,
                message: Some(err.to_string()),
            }),
        }
    }
    Ok(out)
}

fn cleanup_completed_journal_if_backups_gone(backup_root: &Path) -> Result<()> {
    let completed_path = tag_completed_journal_path(backup_root);
    let active_path = tag_journal_path(backup_root);

    let active = load_journal_if_present(&active_path)?;
    if let Some(ref journal) = active
        && journal.state == TagWriteJournalState::Writing
    {
        return Ok(());
    }

    let completed = match load_journal_if_present(&completed_path)? {
        Some(j) if j.state == TagWriteJournalState::Completed => Some(j),
        _ => active.filter(|j| j.state == TagWriteJournalState::Completed),
    };

    if let Some(journal) = completed {
        let any_backup_left = journal
            .entries
            .iter()
            .filter(|entry| entry.status == TagWriteEntryStatus::Written)
            .any(|entry| Path::new(&entry.backup_path).is_file());
        if !any_backup_left {
            try_clear_json_file_artifacts(&completed_path)?;
            try_clear_json_file_artifacts(&active_path)?;
        }
    }
    Ok(())
}

pub fn clear_tag_backup(backup_root: &Path, file_path: &Path) -> Result<()> {
    let primary = tag_backup_path(backup_root, file_path);
    match fs::remove_file(&primary) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(MediaError::Io(err)),
    }
    let legacy = legacy_tag_backup_path(backup_root, file_path);
    if legacy != primary && legacy.is_file() {
        match fs::remove_file(&legacy) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(MediaError::Io(err)),
        }
    }
    cleanup_completed_journal_if_backups_gone(backup_root)?;
    Ok(())
}

pub fn clear_tag_write_journal(backup_root: &Path) -> Result<()> {
    let active_path = tag_journal_path(backup_root);
    let active = load_journal_if_present(&active_path)?;
    if let Some(ref journal) = active
        && journal.state == TagWriteJournalState::Writing
    {
        return Err(MediaError::TagWrite(
            "Cannot clear an interrupted tag write journal; run recovery first".into(),
        ));
    }

    let completed_path = tag_completed_journal_path(backup_root);
    if let Some(completed) = load_journal_if_present(&completed_path)? {
        for entry in &completed.entries {
            let backup = Path::new(&entry.backup_path);
            match fs::remove_file(backup) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(MediaError::Io(err)),
            }
        }
    }
    if let Some(journal) = active {
        for entry in &journal.entries {
            let backup = Path::new(&entry.backup_path);
            match fs::remove_file(backup) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(MediaError::Io(err)),
            }
        }
    }

    try_clear_json_file_artifacts(&completed_path)?;
    try_clear_json_file_artifacts(&active_path)?;
    Ok(())
}
