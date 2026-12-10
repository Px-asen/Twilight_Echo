//! Bounded zero-full-download metadata & cover enrichment over `NetworkSourceSession`:
//! reads `256 KiB` head dynamically extending up to `2 MiB` for ID3v2/FLAC blocks,
//! custom DSF `@20` metadata offset ranged fetches, `128 KiB` tail fallback for trailing
//! ID3v2 / APEv2 (`APETAGEX` + `Cover Art`) / ID3v1 tags, and writes covers to `cover-cache`.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use chrono::Utc;
use lofty::config::ParseOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::id3::v2::Id3v2Tag;
use lofty::picture::MimeType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};
use tokio::io::AsyncReadExt;
use twilight_media::audio_formats::{parse_id3v2_blob, repair_mojibake_text};

use crate::adapters::NetworkSourceSession;
use crate::error::{NetworkError, NetworkResult};
use crate::types::{NetworkEntry, NetworkEntryKind, NetworkEntryMetadata};

/// Initial head chunk size fetched during network enrichment (`256 KiB`).
pub const NETWORK_METADATA_HEAD_BYTES: usize = 256 * 1024;

/// Maximum expanded head chunk size for oversized ID3v2 / FLAC metadata blocks (`2 MiB`).
pub const NETWORK_METADATA_MAX_HEAD_BYTES: usize = 2 * 1024 * 1024;

/// Bounded tail chunk size fetched when trailing tags/covers may reside at EOF (`128 KiB`).
pub const NETWORK_METADATA_TAIL_BYTES: usize = 128 * 1024;

/// Maximum artwork payload size written into `cover-cache` (`8 MiB`).
pub const MAX_COVER_ART_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Default)]
struct ExtractedTags {
    title: Option<String>,
    artist: Option<String>,
    artists: Vec<String>,
    album: Option<String>,
    album_artist: Option<String>,
    duration_secs: Option<f64>,
    track_number: Option<u32>,
    disc_number: Option<u32>,
    year: Option<u32>,
    genre: Option<String>,
    sample_rate: Option<u32>,
    bit_depth: Option<u32>,
    bitrate_kbps: Option<u32>,
    channels: Option<u32>,
    cover_bytes: Option<Vec<u8>>,
    cover_ext: Option<&'static str>,
}

impl ExtractedTags {
    fn is_missing_core_fields(&self) -> bool {
        self.title.is_none() || self.artist.is_none() || self.album.is_none()
    }

    fn merge_from(&mut self, other: Self) {
        if self.title.is_none() {
            self.title = other.title;
        }
        if self.artist.is_none() {
            self.artist = other.artist;
        }
        if self.artists.is_empty() {
            self.artists = other.artists;
        }
        if self.album.is_none() {
            self.album = other.album;
        }
        if self.album_artist.is_none() {
            self.album_artist = other.album_artist;
        }
        if self.duration_secs.is_none() {
            self.duration_secs = other.duration_secs;
        }
        if self.track_number.is_none() {
            self.track_number = other.track_number;
        }
        if self.disc_number.is_none() {
            self.disc_number = other.disc_number;
        }
        if self.year.is_none() {
            self.year = other.year;
        }
        if self.genre.is_none() {
            self.genre = other.genre;
        }
        if self.sample_rate.is_none() {
            self.sample_rate = other.sample_rate;
        }
        if self.bit_depth.is_none() {
            self.bit_depth = other.bit_depth;
        }
        if self.bitrate_kbps.is_none() {
            self.bitrate_kbps = other.bitrate_kbps;
        }
        if self.channels.is_none() {
            self.channels = other.channels;
        }
        if self.cover_bytes.is_none() {
            self.cover_bytes = other.cover_bytes;
            self.cover_ext = other.cover_ext;
        }
    }
}

/// Enriches `entry` without downloading the full remote file, writing any extracted cover
/// artwork into `cover_cache_dir/<entry.id>.<ext>`.
pub async fn enrich_network_entry(
    session: &dyn NetworkSourceSession,
    entry: &NetworkEntry,
    cover_cache_dir: &Path,
) -> NetworkResult<NetworkEntryMetadata> {
    if entry.kind != NetworkEntryKind::Audio {
        return Ok(NetworkEntryMetadata::default());
    }

    let mut head =
        read_bounded_range(session, &entry.remote_path, 0, NETWORK_METADATA_HEAD_BYTES).await?;
    let desired_head = compute_desired_head_bytes(&head);
    if desired_head > head.len() {
        head = expand_head_buffer(session, &entry.remote_path, head, desired_head).await?;
    }

    let mut extracted = ExtractedTags::default();
    let mut dsf_eof_metadata_parsed = false;

    // 1. DSF container header + exact offset `@20` ID3v2 fetch
    if head.starts_with(b"DSD ")
        && let Some(dsf) = parse_dsf_header(&head)
    {
        extracted.sample_rate = dsf.sample_rate;
        extracted.bit_depth = dsf.bit_depth;
        extracted.channels = dsf.channels;
        extracted.duration_secs = dsf.duration_secs;
        if let Some(meta_offset) = dsf.metadata_offset
            && entry.size_bytes.is_none_or(|sz| meta_offset < sz)
        {
            let slice = if let Some(start) = usize::try_from(meta_offset).ok()
                && start < head.len()
            {
                head[start..].to_vec()
            } else {
                read_bounded_range(
                    session,
                    &entry.remote_path,
                    meta_offset,
                    NETWORK_METADATA_MAX_HEAD_BYTES,
                )
                .await
                .unwrap_or_default()
            };
            if slice.starts_with(b"ID3")
                && let Ok(id3) = parse_id3v2_blob(&slice)
            {
                extracted.merge_from(extract_from_id3v2(&id3));
                dsf_eof_metadata_parsed = true;
            }
        }
    }

    // 2. Lofty in-memory probe over bounded head buffer
    if let Some(lofty_tags) = parse_with_lofty_memory(&head) {
        extracted.merge_from(lofty_tags);
    }

    // 3. Direct ID3v2 header fallback in head (handles truncated audio payload)
    if head.starts_with(b"ID3")
        && let Ok(id3) = parse_id3v2_blob(&head)
    {
        extracted.merge_from(extract_from_id3v2(&id3));
    }

    // 4. Tail 128 KiB ranged fallback when essential tags or cover are still missing
    if !dsf_eof_metadata_parsed
        && (extracted.is_missing_core_fields() || extracted.cover_bytes.is_none())
        && let Some(total_size) = entry.size_bytes
        && total_size > head.len() as u64
    {
        let tail_start = total_size.saturating_sub(NETWORK_METADATA_TAIL_BYTES as u64);
        if let Ok(tail) = read_bounded_range(
            session,
            &entry.remote_path,
            tail_start,
            NETWORK_METADATA_TAIL_BYTES,
        )
        .await
        {
            extract_tail_tags(&tail, &mut extracted);
        }
    }

    // 5. Persist extracted cover into cover-cache if present and within 8 MiB limit
    let mut cover_path = None;
    let mut has_cover = false;
    if let Some(bytes) = extracted.cover_bytes.as_deref()
        && !bytes.is_empty()
        && bytes.len() <= MAX_COVER_ART_BYTES
    {
        let ext = extracted
            .cover_ext
            .unwrap_or_else(|| sniff_image_extension(bytes));
        let dest = write_cover_cache_file(cover_cache_dir, &entry.id, ext, bytes).await?;
        has_cover = true;
        cover_path = Some(dest.to_string_lossy().into_owned());
    }

    let existing_dur = entry.metadata.as_ref().and_then(|m| m.duration_secs);
    Ok(NetworkEntryMetadata {
        format: entry
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.format.clone()),
        title: extracted.title,
        artist: extracted.artist,
        artists: (!extracted.artists.is_empty()).then_some(extracted.artists),
        album: extracted.album,
        album_artist: extracted.album_artist,
        duration_secs: extracted.duration_secs.or(existing_dur),
        track_number: extracted.track_number,
        disc_number: extracted.disc_number,
        year: extracted.year,
        genre: extracted.genre,
        sample_rate: extracted.sample_rate,
        bit_depth: extracted.bit_depth,
        bitrate_kbps: extracted.bitrate_kbps,
        channels: extracted.channels,
        has_cover,
        cover_path,
        enriched_at: Some(Utc::now().to_rfc3339()),
    })
}

/// Extracts only the embedded cover art for `entry` via bounded range reads, returning the saved file path.
pub async fn extract_network_entry_cover(
    session: &dyn NetworkSourceSession,
    entry: &NetworkEntry,
    cover_cache_dir: &Path,
) -> NetworkResult<Option<PathBuf>> {
    let meta = enrich_network_entry(session, entry, cover_cache_dir).await?;
    Ok(meta.cover_path.map(PathBuf::from))
}

async fn read_bounded_range(
    session: &dyn NetworkSourceSession,
    remote_path: &str,
    start: u64,
    max_bytes: usize,
) -> NetworkResult<Vec<u8>> {
    let mut stream = session.read_stream(remote_path, start).await?;
    let mut out = Vec::with_capacity(max_bytes.min(64 * 1024));
    let mut chunk = [0u8; 16 * 1024];
    while out.len() < max_bytes {
        let remaining = max_bytes - out.len();
        let to_read = remaining.min(chunk.len());
        let n = stream.read(&mut chunk[..to_read]).await?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..n]);
    }
    Ok(out)
}

async fn expand_head_buffer(
    session: &dyn NetworkSourceSession,
    remote_path: &str,
    mut head: Vec<u8>,
    desired_total: usize,
) -> NetworkResult<Vec<u8>> {
    let target = desired_total.min(NETWORK_METADATA_MAX_HEAD_BYTES);
    if target <= head.len() {
        return Ok(head);
    }
    let needed_extra = target - head.len();
    match read_bounded_range(session, remote_path, head.len() as u64, needed_extra).await {
        Ok(more) => {
            head.extend_from_slice(&more);
            Ok(head)
        }
        Err(NetworkError::ResumeUnsupported { .. }) => {
            read_bounded_range(session, remote_path, 0, target).await
        }
        Err(err) => Err(err),
    }
}

fn compute_desired_head_bytes(head: &[u8]) -> usize {
    if head.starts_with(b"ID3") && head.len() >= 10 {
        let syncsafe = ((u32::from(head[6] & 0x7F)) << 21)
            | ((u32::from(head[7] & 0x7F)) << 14)
            | ((u32::from(head[8] & 0x7F)) << 7)
            | u32::from(head[9] & 0x7F);
        let needed = (syncsafe as usize).saturating_add(10 + 4096);
        return needed.min(NETWORK_METADATA_MAX_HEAD_BYTES);
    }

    if head.starts_with(b"fLaC") && head.len() >= 8 {
        let mut offset = 4usize;
        while offset + 4 <= head.len() {
            let header = head[offset];
            let is_last = (header & 0x80) != 0;
            let len = (usize::from(head[offset + 1]) << 16)
                | (usize::from(head[offset + 2]) << 8)
                | usize::from(head[offset + 3]);
            offset = offset.saturating_add(4).saturating_add(len);
            if is_last || offset > NETWORK_METADATA_MAX_HEAD_BYTES {
                break;
            }
        }
        return offset
            .saturating_add(4096)
            .min(NETWORK_METADATA_MAX_HEAD_BYTES);
    }

    NETWORK_METADATA_HEAD_BYTES
}

struct DsfHeaderInfo {
    sample_rate: Option<u32>,
    bit_depth: Option<u32>,
    channels: Option<u32>,
    duration_secs: Option<f64>,
    metadata_offset: Option<u64>,
}

fn parse_dsf_header(head: &[u8]) -> Option<DsfHeaderInfo> {
    if head.len() < 80 || &head[0..4] != b"DSD " {
        return None;
    }
    let metadata_offset = u64::from_le_bytes(head[20..28].try_into().ok()?);
    if &head[28..32] != b"fmt " {
        return Some(DsfHeaderInfo {
            sample_rate: None,
            bit_depth: Some(1),
            channels: None,
            duration_secs: None,
            metadata_offset: (metadata_offset > 0).then_some(metadata_offset),
        });
    }
    let channels = u32::from_le_bytes(head[52..56].try_into().ok()?);
    let sample_rate = u32::from_le_bytes(head[56..60].try_into().ok()?);
    let bits_per_sample = u32::from_le_bytes(head[60..64].try_into().ok()?);
    let sample_count = u64::from_le_bytes(head[64..72].try_into().ok()?);
    let duration_secs = (sample_rate > 0 && sample_count > 0)
        .then_some(sample_count as f64 / f64::from(sample_rate));

    Some(DsfHeaderInfo {
        sample_rate: (sample_rate > 0).then_some(sample_rate),
        bit_depth: (bits_per_sample > 0).then_some(bits_per_sample),
        channels: (channels > 0).then_some(channels),
        duration_secs,
        metadata_offset: (metadata_offset > 0).then_some(metadata_offset),
    })
}

fn parse_with_lofty_memory(bytes: &[u8]) -> Option<ExtractedTags> {
    let probe = Probe::new(Cursor::new(bytes))
        .options(ParseOptions::new().read_properties(true))
        .guess_file_type()
        .unwrap_or_else(|_| {
            Probe::new(Cursor::new(bytes)).options(ParseOptions::new().read_properties(true))
        });
    let tagged = probe.read().ok()?;
    let mut out = ExtractedTags::default();
    let props = tagged.properties();
    let secs = props.duration().as_secs_f64();
    if secs > 0.0 {
        out.duration_secs = Some(secs);
    }
    out.sample_rate = props.sample_rate();
    out.bit_depth = props.bit_depth().map(u32::from);
    out.bitrate_kbps = props.audio_bitrate();
    out.channels = props.channels().map(u32::from);

    if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
        out.merge_from(extract_from_lofty_tag(tag));
    }
    for tag in tagged.tags() {
        out.merge_from(extract_from_lofty_tag(tag));
    }
    Some(out)
}

fn extract_from_lofty_tag(tag: &Tag) -> ExtractedTags {
    let mut out = ExtractedTags {
        title: clean_tag_str(tag.title().as_deref()),
        artist: clean_tag_str(tag.artist().as_deref()),
        album: clean_tag_str(tag.album().as_deref()),
        album_artist: clean_tag_str(tag.get_string(ItemKey::AlbumArtist)),
        track_number: tag.track(),
        disc_number: tag.disk(),
        year: tag.date().map(|ts| u32::from(ts.year)),
        genre: clean_tag_str(tag.genre().as_deref()),
        ..ExtractedTags::default()
    };
    if let Some(artist) = out.artist.clone() {
        out.artists = split_artist_values(&artist);
    }
    if let Some(pic) = tag
        .pictures()
        .iter()
        .find(|p| p.pic_type() == lofty::picture::PictureType::CoverFront)
        .or_else(|| tag.pictures().first())
    {
        out.cover_bytes = Some(pic.data().to_vec());
        out.cover_ext = pic.mime_type().map(mime_to_ext);
    }
    out
}

fn extract_from_id3v2(id3: &Id3v2Tag) -> ExtractedTags {
    let tag: Tag = id3.clone().into();
    extract_from_lofty_tag(&tag)
}

fn extract_tail_tags(tail: &[u8], out: &mut ExtractedTags) {
    // 1. Scan for trailing ID3v2 header
    if let Some(pos) = find_trailing_id3v2(tail)
        && let Ok(id3) = parse_id3v2_blob(&tail[pos..])
    {
        out.merge_from(extract_from_id3v2(&id3));
    }

    // 2. APEv2 footer at EOF or immediately preceding 128-byte ID3v1
    if let Some(ape) = parse_trailing_apev2(tail) {
        out.merge_from(ape);
    }

    // 3. ID3v1 128-byte block at very end
    if let Some(id3v1) = parse_id3v1(tail) {
        out.merge_from(id3v1);
    }
}

fn find_trailing_id3v2(tail: &[u8]) -> Option<usize> {
    tail.windows(10).position(|w| {
        &w[0..3] == b"ID3"
            && matches!(w[3], 2..=4)
            && w[4] != 0xFF
            && (w[6] & 0x80) == 0
            && (w[7] & 0x80) == 0
            && (w[8] & 0x80) == 0
            && (w[9] & 0x80) == 0
    })
}

fn parse_trailing_apev2(tail: &[u8]) -> Option<ExtractedTags> {
    let footer_end = if tail.len() >= 128 && &tail[tail.len() - 128..tail.len() - 125] == b"TAG" {
        tail.len() - 128
    } else {
        tail.len()
    };
    if footer_end < 32 {
        return None;
    }
    let footer = &tail[footer_end - 32..footer_end];
    if &footer[0..8] != b"APETAGEX" {
        return None;
    }
    let version = u32::from_le_bytes(footer[8..12].try_into().ok()?);
    if version != 1000 && version != 2000 {
        return None;
    }
    let tag_size = u32::from_le_bytes(footer[12..16].try_into().ok()?) as usize;
    let item_count = u32::from_le_bytes(footer[16..20].try_into().ok()?) as usize;
    if tag_size < 32 || tag_size > footer_end || item_count > 1024 {
        return None;
    }
    let items_slice = &tail[footer_end - tag_size..footer_end - 32];
    let mut cursor = 0usize;
    let mut out = ExtractedTags::default();

    for _ in 0..item_count {
        if cursor + 8 > items_slice.len() {
            break;
        }
        let val_len = u32::from_le_bytes(items_slice[cursor..cursor + 4].try_into().ok()?) as usize;
        let flags = u32::from_le_bytes(items_slice[cursor + 4..cursor + 8].try_into().ok()?);
        cursor += 8;

        let Some(nul_rel) = items_slice[cursor..].iter().position(|&b| b == 0) else {
            break;
        };
        let key =
            String::from_utf8_lossy(&items_slice[cursor..cursor + nul_rel]).to_ascii_lowercase();
        cursor += nul_rel + 1;
        if cursor + val_len > items_slice.len() {
            break;
        }
        let val_bytes = &items_slice[cursor..cursor + val_len];
        cursor += val_len;

        let is_binary = (flags & 0x06) == 0x02;
        if is_binary && key.starts_with("cover art") {
            if let Some(sep) = val_bytes.iter().position(|&b| b == 0) {
                let img = &val_bytes[sep + 1..];
                if !img.is_empty() && img.len() <= MAX_COVER_ART_BYTES {
                    out.cover_ext = Some(sniff_image_extension(img));
                    out.cover_bytes = Some(img.to_vec());
                }
            }
            continue;
        }

        let text =
            repair_mojibake_text(String::from_utf8_lossy(val_bytes).trim_matches('\0').trim());
        if text.is_empty() {
            continue;
        }
        match key.as_str() {
            "title" => out.title = Some(text),
            "artist" => {
                out.artists = split_artist_values(&text);
                out.artist = Some(text);
            }
            "album" => out.album = Some(text),
            "album artist" | "albumartist" => out.album_artist = Some(text),
            "track" => out.track_number = parse_slash_u32(&text),
            "disc" => out.disc_number = parse_slash_u32(&text),
            "year" | "date" => {
                if text.len() >= 4 {
                    out.year = text[..4].parse().ok();
                }
            }
            "genre" => out.genre = Some(text),
            _ => {}
        }
    }

    Some(out)
}

fn parse_id3v1(tail: &[u8]) -> Option<ExtractedTags> {
    if tail.len() < 128 {
        return None;
    }
    let block = &tail[tail.len() - 128..];
    if &block[0..3] != b"TAG" {
        return None;
    }
    let decode = |slice: &[u8]| -> Option<String> {
        let trimmed_bytes = slice.split(|&b| b == 0).next().unwrap_or(slice);
        let raw = String::from_utf8_lossy(trimmed_bytes).trim().to_owned();
        clean_tag_str(Some(&raw))
    };

    let mut out = ExtractedTags {
        title: decode(&block[3..33]),
        artist: decode(&block[33..63]),
        album: decode(&block[63..93]),
        year: decode(&block[93..97]).and_then(|s| s.parse().ok()),
        ..ExtractedTags::default()
    };
    if let Some(artist) = out.artist.clone() {
        out.artists = split_artist_values(&artist);
    }
    // ID3v1.1 stores track number at byte 126 when byte 125 is NUL.
    if block[125] == 0 && block[126] != 0 {
        out.track_number = Some(u32::from(block[126]));
    }
    Some(out)
}

fn clean_tag_str(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(repair_mojibake_text)
        .filter(|s| !s.trim().is_empty())
}

fn split_artist_values(raw: &str) -> Vec<String> {
    raw.split([';', '/', '、'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn parse_slash_u32(raw: &str) -> Option<u32> {
    raw.split('/').next()?.trim().parse().ok()
}

fn mime_to_ext(mime: &MimeType) -> &'static str {
    match mime {
        MimeType::Png => "png",
        MimeType::Gif => "gif",
        MimeType::Bmp => "bmp",
        MimeType::Tiff => "tiff",
        _ => "jpg",
    }
}

fn sniff_image_extension(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(b"GIF8") {
        "gif"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        "jpg"
    }
}

async fn write_cover_cache_file(
    cover_cache_dir: &Path,
    entry_id: &str,
    ext: &str,
    bytes: &[u8],
) -> NetworkResult<PathBuf> {
    tokio::fs::create_dir_all(cover_cache_dir).await?;
    let dest = cover_cache_dir.join(format!("{entry_id}.{ext}"));
    let tmp = cover_cache_dir.join(format!("{entry_id}.{ext}.tmp"));
    tokio::fs::write(&tmp, bytes).await?;
    if tokio::fs::metadata(&dest).await.is_ok() {
        let _ = tokio::fs::remove_file(&dest).await;
    }
    tokio::fs::rename(&tmp, &dest).await?;
    Ok(dest)
}
