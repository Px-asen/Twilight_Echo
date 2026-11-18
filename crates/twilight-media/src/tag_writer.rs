//! Crash-safe audio tag mutation engine with `TagWriteJournal` v2, per-file
//! `.bak` staging, startup reverse-order rollback recovery, explicit undo,
//! strict input/cover validation, and `lofty` + DSD tag persistence.

use std::fs::{self, File};
use std::io::Write;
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
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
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

pub fn tag_backup_path(backup_root: &Path, file_path: &Path) -> PathBuf {
    let encoded = URL_SAFE_NO_PAD.encode(file_path.to_string_lossy().as_bytes());
    backup_root.join(format!("{encoded}.bak"))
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

pub fn write_tags_direct(file_path: &Path, input: &TagWriteInput) -> Result<()> {
    let validated = validate_tag_write_input(input)?;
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
        mutate_lofty_tag(&mut tag, &validated)?;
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
        mutate_lofty_tag(&mut tag, &validated)?;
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
    mutate_lofty_tag(tag, &validated)?;

    tagged_file
        .save_to_path(file_path, WriteOptions::default())
        .map_err(|e| MediaError::Tag {
            path: file_path.to_path_buf(),
            message: e.to_string(),
        })
}

fn copy_file_synced(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let bytes = fs::read(src)?;
    let mut file = File::create(dst)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    Ok(())
}

fn new_batch_id(items: &[TagWriteItem]) -> String {
    let seq = BATCH_COUNTER.fetch_add(1, Ordering::Relaxed);
    let now = Utc::now().to_rfc3339();
    let mut hasher = Sha256::new();
    hasher.update(now.as_bytes());
    hasher.update(seq.to_le_bytes());
    for item in items {
        hasher.update(item.file_path.to_string_lossy().as_bytes());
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
                entry.error = Some(format!("Rollback failed: {err}"));
            }
        }
    }
    journal.state = TagWriteJournalState::RolledBack;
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
        if item.file_path.as_os_str().is_empty() {
            return Err(MediaError::InvalidInput(
                "Tag target filePath is empty".into(),
            ));
        }
        if !item.file_path.is_file() {
            return Err(MediaError::InvalidInput(format!(
                "Tag target does not exist: {}",
                item.file_path.display()
            )));
        }
        validated_items.push(TagWriteItem {
            file_path: item.file_path.clone(),
            tags: validate_tag_write_input(&item.tags)?,
        });
    }

    fs::create_dir_all(backup_root)?;
    let journal_path = tag_journal_path(backup_root);
    match load_json_file_with_backup(&journal_path, journal_options(), is_valid_tag_write_journal)?
    {
        JsonFileLoadResult::Loaded(existing)
        | JsonFileLoadResult::Recovered {
            value: existing, ..
        } if existing.state == TagWriteJournalState::Writing => {
            return Err(MediaError::TagWrite(
                "Interrupted tag write batch requires startup recovery before starting a new batch"
                    .into(),
            ));
        }
        _ => {}
    }

    let now = Utc::now().to_rfc3339();
    let entries = validated_items
        .iter()
        .map(|item| TagWriteJournalEntry {
            file_path: item.file_path.to_string_lossy().to_string(),
            backup_path: tag_backup_path(backup_root, &item.file_path)
                .to_string_lossy()
                .to_string(),
            status: TagWriteEntryStatus::Pending,
            error: None,
        })
        .collect();

    let mut journal = TagWriteJournal {
        version: 2,
        batch_id: new_batch_id(&validated_items),
        state: TagWriteJournalState::Writing,
        created_at: now.clone(),
        updated_at: now,
        entries,
    };
    persist_journal(backup_root, &journal)?;

    for (idx, item) in validated_items.iter().enumerate() {
        let backup = PathBuf::from(&journal.entries[idx].backup_path);
        if let Err(err) = copy_file_synced(&item.file_path, &backup) {
            journal.entries[idx].status = TagWriteEntryStatus::Failed;
            journal.entries[idx].error = Some(format!("Failed to create backup: {err}"));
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

        if let Err(err) = write_tags_direct(&item.file_path, &item.tags) {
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

    Ok(TagWriteBatchResult {
        batch_id: journal.batch_id.clone(),
        state: journal.state,
        rolled_back: false,
        results: results_from_journal(&journal),
    })
}

pub fn recover_interrupted_tag_writes(backup_root: &Path) -> Result<Option<TagWriteBatchResult>> {
    let journal_path = tag_journal_path(backup_root);
    let mut journal = match load_json_file_with_backup(
        &journal_path,
        journal_options(),
        is_valid_tag_write_journal,
    )? {
        JsonFileLoadResult::Missing => return Ok(None),
        JsonFileLoadResult::Loaded(j) | JsonFileLoadResult::Recovered { value: j, .. } => j,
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
        let backup = tag_backup_path(backup_root, file_path);
        if !backup.is_file() {
            out.push(TagOperationResult {
                file_path: file_path.clone(),
                status: TagOperationStatus::Failed,
                message: Some("No backup exists for file".into()),
            });
            continue;
        }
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

pub fn clear_tag_backup(backup_root: &Path, file_path: &Path) -> Result<()> {
    let backup = tag_backup_path(backup_root, file_path);
    match fs::remove_file(&backup) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(MediaError::Io(err)),
    }
}
