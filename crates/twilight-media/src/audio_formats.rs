//! Specialized container & encoding helpers beyond generic `lofty` tag access:
//! - RIFF/RF64/BW64 WAV `fmt `, `ds64`, `bext`, and `LIST/INFO` metadata + CJK mojibake repair
//! - MP4/ALAC `stsd/alac` cookie depth & sample-rate inspection
//! - DSF / DFF (DSDIFF) DSD container properties + embedded ID3v2 read/write
//! - NetEase Cloud Music `163 key(Don't modify):` AES-128-ECB comment payload extraction

use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

use aes::Aes128;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use cipher::block_padding::Pkcs7;
use cipher::{BlockModeDecrypt, KeyInit};
use encoding_rs::{BIG5, EUC_JP, GB18030, ISO_2022_JP, SHIFT_JIS, UTF_8, WINDOWS_1252};
use lofty::config::{ParseOptions, WriteOptions};
use lofty::id3::v2::Id3v2Tag;
use lofty::mpeg::MpegFile;
use lofty::prelude::{AudioFile, TagExt};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::error::{MediaError, Result};

const MAX_WAVE_SCAN_BYTES: u64 = 512 * 1024;
const NCM_COMMENT_PREFIX: &str = "163 key(Don't modify):";
const NCM_COMMENT_KEY: [u8; 16] = *b"#14ljk_!\\]&0U<'(";

type Aes128EcbDec = ecb::Decryptor<Aes128>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveMetadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    pub track_number: Option<u32>,
    pub duration: Option<f64>,
    pub sample_rate: Option<u32>,
    pub bitrate: Option<u32>,
    pub bit_depth: Option<u16>,
    pub codec: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mp4AlacFormat {
    pub bit_depth: u8,
    pub sample_rate: u32,
}

#[derive(Debug, Clone)]
pub struct DsdContainerInfo {
    pub format_name: &'static str,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub bit_depth: u8,
    pub duration_seconds: Option<f64>,
    pub id3v2_tag: Option<Id3v2Tag>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NcmArtistRef {
    pub id: Option<i64>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NcmFileIdentity {
    pub music_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub artists: Vec<NcmArtistRef>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNcmPayload {
    music_id: serde_json::Value,
    #[serde(default)]
    album_id: Option<serde_json::Value>,
    #[serde(default)]
    music_name: Option<String>,
    #[serde(default)]
    album: Option<String>,
    #[serde(default)]
    duration: Option<serde_json::Value>,
    #[serde(default)]
    artist: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Clone)]
struct DecodedCandidate {
    text: String,
    score: i64,
}

fn cjk_count(text: &str) -> i64 {
    text.chars()
        .filter(|&c| {
            matches!(
                c as u32,
                0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF
            )
        })
        .count() as i64
}

fn common_punct_count(text: &str) -> i64 {
    text.chars()
        .filter(|c| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    ' ' | '-' | '_' | '.' | ',' | '(' | ')' | '[' | ']' | '&' | '/'
                )
        })
        .count() as i64
}

fn halfwidth_kana_count(text: &str) -> i64 {
    text.chars()
        .filter(|&c| (0xFF61..=0xFF9F).contains(&(c as u32)))
        .count() as i64
}

fn garble_latin_count(text: &str) -> i64 {
    text.chars()
        .filter(|&c| {
            matches!(
                c as u32,
                0x00C0..=0x00FF | 0x0100..=0x024F | 0x0400..=0x04FF | 0x2500..=0x257F
            )
        })
        .count() as i64
}

fn non_bmp_count(text: &str) -> i64 {
    text.chars().filter(|&c| (c as u32) > 0xFFFF).count() as i64
}

pub fn is_suspicious_mojibake(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    if value.contains('\u{FFFD}') {
        return true;
    }
    let has_c1_or_latin_ext = value
        .chars()
        .any(|c| matches!(c as u32, 0x0080..=0x00FF | 0x2500..=0x257F));
    if has_c1_or_latin_ext && cjk_count(value) == 0 {
        return true;
    }
    let cjk = cjk_count(value);
    value.chars().count() >= 4 && cjk == 0 && garble_latin_count(value) >= 2
}

fn score_decoded_wave_text(text: &str, encoding: &str) -> i64 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return i64::MIN / 2;
    }
    let cjk = cjk_count(trimmed);
    let non_bmp = non_bmp_count(trimmed);
    let common_punct = common_punct_count(trimmed);
    let halfwidth_kana = halfwidth_kana_count(trimmed);
    let garble_latin = garble_latin_count(trimmed);
    let replacement = trimmed.chars().filter(|&c| c == '\u{FFFD}').count() as i64;
    let control = trimmed
        .chars()
        .filter(|&c| {
            let code = c as u32;
            (code < 0x20 && code != 0x09 && code != 0x0A && code != 0x0D)
                || (0x7F..=0x9F).contains(&code)
        })
        .count() as i64;
    let private_use = trimmed
        .chars()
        .filter(|&c| (0xE000..=0xF8FF).contains(&(c as u32)))
        .count() as i64;

    let mut score = cjk * 8 + common_punct
        - non_bmp * 20
        - halfwidth_kana * 10
        - garble_latin * 6
        - replacement * 100
        - control * 40
        - private_use * 30;
    if encoding == "utf-8" {
        score += 4;
    }
    if encoding == "gb18030" && cjk > 0 {
        score += 2;
    }
    if encoding == "windows-1252" {
        score -= 2;
    }
    score
}

fn trim_wave_bytes(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    &bytes[..end]
}

fn decode_strict(encoding: &'static encoding_rs::Encoding, bytes: &[u8]) -> Option<String> {
    encoding
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|cow| cow.into_owned())
}

fn decode_utf16_le(bytes: &[u8]) -> String {
    let even_len = bytes.len() & !1;
    let units: Vec<u16> = bytes[..even_len]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

fn decode_utf16_be(bytes: &[u8]) -> String {
    let even_len = bytes.len() & !1;
    let units: Vec<u16> = bytes[..even_len]
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

fn clean_decoded_text(text: &str) -> String {
    text.replace('\0', "").trim().to_string()
}

pub fn decode_wave_text(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }

    if bytes.len() >= 2 {
        if bytes[0] == 0xFF && bytes[1] == 0xFE {
            let trimmed = trim_wave_bytes_utf16(&bytes[2..]);
            let decoded = clean_decoded_text(&decode_utf16_le(trimmed));
            return (!decoded.is_empty()).then_some(decoded);
        }
        if bytes[0] == 0xFE && bytes[1] == 0xFF {
            let trimmed = trim_wave_bytes_utf16(&bytes[2..]);
            let decoded = clean_decoded_text(&decode_utf16_be(trimmed));
            return (!decoded.is_empty()).then_some(decoded);
        }
    }

    if bytes.len() >= 4 && bytes.len().is_multiple_of(2) {
        let mut even_zeros = 0usize;
        let mut odd_zeros = 0usize;
        for (idx, &b) in bytes.iter().enumerate() {
            if b == 0 {
                if idx.is_multiple_of(2) {
                    even_zeros += 1;
                } else {
                    odd_zeros += 1;
                }
            }
        }
        let pairs = bytes.len() / 2;
        if pairs > 0 {
            if odd_zeros * 10 >= pairs * 4 && even_zeros * 10 < pairs * 2 {
                let trimmed = trim_wave_bytes_utf16(bytes);
                let decoded = clean_decoded_text(&decode_utf16_le(trimmed));
                return (!decoded.is_empty()).then_some(decoded);
            }
            if even_zeros * 10 >= pairs * 4 && odd_zeros * 10 < pairs * 2 {
                let trimmed = trim_wave_bytes_utf16(bytes);
                let decoded = clean_decoded_text(&decode_utf16_be(trimmed));
                return (!decoded.is_empty()).then_some(decoded);
            }
        }
    }

    let trimmed_bytes = trim_wave_bytes(bytes);
    if trimmed_bytes.is_empty() {
        return None;
    }

    let mut trimmed_bytes = trimmed_bytes;
    if trimmed_bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        trimmed_bytes = &trimmed_bytes[3..];
    }

    if let Some(utf8_text) = decode_strict(UTF_8, trimmed_bytes) {
        let clean = clean_decoded_text(&utf8_text);
        if !clean.is_empty() && !is_suspicious_mojibake(&clean) {
            return Some(clean);
        }
    }

    let candidates_spec: [(&str, &'static encoding_rs::Encoding); 7] = [
        ("utf-8", UTF_8),
        ("gb18030", GB18030),
        ("shift_jis", SHIFT_JIS),
        ("euc-jp", EUC_JP),
        ("iso-2022-jp", ISO_2022_JP),
        ("big5", BIG5),
        ("windows-1252", WINDOWS_1252),
    ];

    let mut best: Option<DecodedCandidate> = None;
    for (name, enc) in candidates_spec {
        if let Some(decoded) = decode_strict(enc, trimmed_bytes) {
            let clean = clean_decoded_text(&decoded);
            if clean.is_empty() {
                continue;
            }
            let score = score_decoded_wave_text(&clean, name);
            if best.as_ref().is_none_or(|prev| score > prev.score) {
                best = Some(DecodedCandidate { text: clean, score });
            }
        }
    }

    if let Some(best) = best {
        return Some(best.text);
    }

    let (lossy, _, _) = GB18030.decode(trimmed_bytes);
    let clean = clean_decoded_text(&lossy);
    (!clean.is_empty()).then_some(clean)
}

fn trim_wave_bytes_utf16(bytes: &[u8]) -> &[u8] {
    let mut end = bytes.len() & !1;
    let mut i = 0;
    while i + 1 < end {
        if bytes[i] == 0 && bytes[i + 1] == 0 {
            end = i;
            break;
        }
        i += 2;
    }
    &bytes[..end]
}

fn extract_latin1_bytes(value: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut has_high = false;
    for ch in value.chars() {
        let code = ch as u32;
        if code > 0xFF {
            return None;
        }
        if code >= 0x80 {
            has_high = true;
        }
        bytes.push(code as u8);
    }
    has_high.then_some(bytes)
}

pub fn repair_mojibake_text(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Some(latin1) = extract_latin1_bytes(trimmed) else {
        return trimmed.to_string();
    };
    let current_score = score_decoded_wave_text(trimmed, "windows-1252");
    let Some(recovered) = decode_wave_text(&latin1) else {
        return trimmed.to_string();
    };
    if recovered.is_empty() {
        return trimmed.to_string();
    }
    let recovered_score = score_decoded_wave_text(&recovered, "gb18030");
    if recovered_score > current_score {
        recovered
    } else {
        trimmed.to_string()
    }
}

pub fn choose_wave_text(primary: Option<&str>, wave_text: Option<&str>) -> Option<String> {
    choose_decoded_wave_text(primary.map(repair_mojibake_text).as_deref(), wave_text)
}

pub(crate) fn choose_decoded_wave_text(primary: Option<&str>, wave_text: Option<&str>) -> Option<String> {
    let primary_clean = primary.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let wave_clean = wave_text
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    match (primary_clean, wave_clean) {
        (None, None) => None,
        (None, Some(w)) => Some(w),
        (Some(p), None) => Some(p),
        (Some(p), Some(w)) => {
            if is_suspicious_mojibake(&p) && !is_suspicious_mojibake(&w) {
                return Some(w);
            }
            let p_score = score_decoded_wave_text(&p, "utf-8");
            let w_score = score_decoded_wave_text(&w, "gb18030");
            if w_score > p_score + 4 {
                Some(w)
            } else {
                Some(p)
            }
        }
    }
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    buf.get(off..off + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    buf.get(off..off + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_le(buf: &[u8], off: usize) -> Option<u64> {
    buf.get(off..off + 8)
        .map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

fn read_u16_be(buf: &[u8], off: usize) -> Option<u16> {
    buf.get(off..off + 2)
        .map(|s| u16::from_be_bytes([s[0], s[1]]))
}

fn read_u32_be(buf: &[u8], off: usize) -> Option<u32> {
    buf.get(off..off + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_be(buf: &[u8], off: usize) -> Option<u64> {
    buf.get(off..off + 8)
        .map(|s| u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

fn fourcc(buf: &[u8], off: usize) -> Option<&[u8; 4]> {
    buf.get(off..off + 4)?.try_into().ok()
}

fn parse_year_digits(raw: &str) -> Option<u32> {
    let bytes = raw.as_bytes();
    for win in bytes.windows(4) {
        if win.iter().all(|b| b.is_ascii_digit())
            && let Ok(s) = std::str::from_utf8(win)
            && let Ok(y) = s.parse::<u32>()
            && (1000..=9999).contains(&y)
        {
            return Some(y);
        }
    }
    None
}

fn parse_track_number(raw: &str) -> Option<u32> {
    let digits: String = raw
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let num = digits.parse::<u32>().ok()?;
    (num > 0).then_some(num)
}

fn parse_info_list(chunk: &[u8], out: &mut WaveMetadata) {
    let mut offset = 4usize;
    while offset + 8 <= chunk.len() {
        let Some(sub_id) = fourcc(chunk, offset) else {
            break;
        };
        let Some(sub_size) = read_u32_le(chunk, offset + 4) else {
            break;
        };
        let start = offset + 8;
        let end = start.saturating_add(sub_size as usize).min(chunk.len());
        if let Some(value) = decode_wave_text(&chunk[start..end]) {
            match sub_id {
                b"INAM" | b"TITL" => out.title = Some(value),
                b"IART" => out.artist = Some(value),
                b"IPRD" => out.album = Some(value),
                b"IGNR" | b"GNRE" => out.genre = Some(value),
                b"ICRD" | b"IRPD" | b"IYEA" | b"YEAR" => {
                    if let Some(y) = parse_year_digits(&value) {
                        out.year = Some(y);
                    }
                }
                b"ITRK" | b"IPRT" => {
                    if let Some(t) = parse_track_number(&value) {
                        out.track_number = Some(t);
                    }
                }
                _ => {}
            }
        }
        offset = start.saturating_add(sub_size as usize + (sub_size as usize % 2));
    }
}

fn read_exact_at(file: &mut File, pos: u64, buf: &mut [u8]) -> std::io::Result<usize> {
    file.seek(SeekFrom::Start(pos))?;
    let mut read = 0usize;
    while read < buf.len() {
        let n = file.read(&mut buf[read..])?;
        if n == 0 {
            break;
        }
        read += n;
    }
    Ok(read)
}

pub fn read_wave_metadata(path: &Path) -> Result<Option<WaveMetadata>> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(err) => return Err(MediaError::Io(err)),
    };
    let file_size = file.metadata()?.len();
    if file_size < 12 {
        return Ok(None);
    }

    let mut header = [0u8; 12];
    if read_exact_at(&mut file, 0, &mut header)? < 12 {
        return Ok(None);
    }
    let container = &header[0..4];
    if (container != b"RIFF" && container != b"RF64" && container != b"BW64")
        || &header[8..12] != b"WAVE"
    {
        return Ok(None);
    }

    let mut result = WaveMetadata {
        title: None,
        artist: None,
        album: None,
        genre: None,
        year: None,
        track_number: None,
        duration: None,
        sample_rate: None,
        bitrate: None,
        bit_depth: None,
        codec: Some("WAV".to_string()),
    };

    let mut ds64_data_size: Option<u64> = None;
    let mut ds64_sample_count: Option<u64> = None;
    let mut data_size: Option<u64> = None;
    let mut byte_rate: Option<u32> = None;
    let mut bext_title: Option<String> = None;
    let mut bext_artist: Option<String> = None;
    let mut bext_year: Option<u32> = None;

    let mut offset = 12u64;
    while offset + 8 <= file_size {
        let mut chunk_hdr = [0u8; 8];
        if read_exact_at(&mut file, offset, &mut chunk_hdr)? < 8 {
            break;
        }
        let chunk_id: [u8; 4] = chunk_hdr[0..4].try_into().unwrap_or([0; 4]);
        let raw_size = u32::from_le_bytes([chunk_hdr[4], chunk_hdr[5], chunk_hdr[6], chunk_hdr[7]]);
        let chunk_size: u64 = if raw_size == 0xFFFF_FFFF {
            ds64_data_size.unwrap_or(0)
        } else {
            u64::from(raw_size)
        };
        let payload_offset = offset + 8;

        match &chunk_id {
            b"ds64" => {
                if chunk_size >= 24 {
                    let read_len = chunk_size.min(64) as usize;
                    let mut buf = vec![0u8; read_len];
                    if read_exact_at(&mut file, payload_offset, &mut buf)? >= 24 {
                        ds64_data_size = read_u64_le(&buf, 8);
                        ds64_sample_count = read_u64_le(&buf, 16);
                    }
                }
            }
            b"fmt " => {
                if chunk_size >= 16 {
                    let read_len = chunk_size.min(64) as usize;
                    let mut buf = vec![0u8; read_len];
                    if read_exact_at(&mut file, payload_offset, &mut buf)? >= 16 {
                        let format_tag = read_u16_le(&buf, 0);
                        result.sample_rate = read_u32_le(&buf, 4);
                        byte_rate = read_u32_le(&buf, 8);
                        if let Some(bits) = read_u16_le(&buf, 14)
                            && bits > 0
                        {
                            result.bit_depth = Some(bits);
                        }
                        if let Some(br) = byte_rate
                            && br > 0
                        {
                            result.bitrate = Some(br.saturating_mul(8));
                        }
                        result.codec = Some(match format_tag {
                            Some(3) => "WAVE-FLOAT".to_string(),
                            Some(1) | Some(0xFFFE) => "PCM".to_string(),
                            _ => "WAV".to_string(),
                        });
                    }
                }
            }
            b"data" => {
                data_size = Some(chunk_size);
            }
            b"LIST" => {
                if chunk_size >= 4 && chunk_size <= MAX_WAVE_SCAN_BYTES {
                    let mut list_hdr = [0u8; 4];
                    if read_exact_at(&mut file, payload_offset, &mut list_hdr)? == 4
                        && &list_hdr == b"INFO"
                    {
                        let mut buf = vec![0u8; chunk_size as usize];
                        if read_exact_at(&mut file, payload_offset, &mut buf)? == buf.len() {
                            parse_info_list(&buf, &mut result);
                        }
                    }
                }
            }
            b"bext" => {
                if chunk_size > 0 && chunk_size <= MAX_WAVE_SCAN_BYTES {
                    let read_len = chunk_size.min(348) as usize;
                    let mut buf = vec![0u8; read_len];
                    if read_exact_at(&mut file, payload_offset, &mut buf)? == read_len {
                        let desc_end = read_len.min(256);
                        if let Some(t) = decode_wave_text(&buf[0..desc_end]) {
                            bext_title = Some(t);
                        }
                        if read_len >= 288
                            && let Some(a) = decode_wave_text(&buf[256..288])
                        {
                            bext_artist = Some(a);
                        }
                        if read_len >= 330
                            && let Some(d) = decode_wave_text(&buf[320..330])
                            && let Some(y) = parse_year_digits(&d)
                        {
                            bext_year = Some(y);
                        }
                    }
                }
            }
            _ => {}
        }

        let padded = chunk_size + (chunk_size % 2);
        let next = payload_offset.saturating_add(padded);
        if next <= offset {
            break;
        }
        offset = next;
    }

    if result.title.is_none() {
        result.title = bext_title;
    }
    if result.artist.is_none() {
        result.artist = bext_artist;
    }
    if result.year.is_none() {
        result.year = bext_year;
    }

    if let (Some(samples), Some(sr)) = (ds64_sample_count, result.sample_rate)
        && samples > 0
        && sr > 0
    {
        result.duration = Some(samples as f64 / f64::from(sr));
    } else if let (Some(bytes), Some(br)) = (data_size, byte_rate)
        && bytes > 0
        && br > 0
    {
        result.duration = Some(bytes as f64 / f64::from(br));
    }

    Ok(Some(result))
}

fn find_iso_box(
    file: &mut File,
    start: u64,
    end: u64,
    target: &[u8; 4],
) -> Result<Option<(u64, u64)>> {
    let mut offset = start;
    while offset + 8 <= end {
        let mut hdr = [0u8; 8];
        if read_exact_at(file, offset, &mut hdr)? < 8 {
            break;
        }
        let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let box_type: [u8; 4] = hdr[4..8].try_into().unwrap_or([0; 4]);
        let (header_len, box_size) = if size32 == 1 {
            if offset + 16 > end {
                break;
            }
            let mut ext = [0u8; 8];
            if read_exact_at(file, offset + 8, &mut ext)? < 8 {
                break;
            }
            (16u64, u64::from_be_bytes(ext))
        } else if size32 == 0 {
            (8u64, end - offset)
        } else {
            (8u64, u64::from(size32))
        };

        if box_size < header_len {
            break;
        }
        let box_end = offset.saturating_add(box_size).min(end);
        let data_start = offset + header_len;
        if &box_type == target {
            return Ok(Some((data_start, box_end)));
        }
        offset = box_end;
    }
    Ok(None)
}

fn parse_stsd_alac(stsd: &[u8]) -> Option<Mp4AlacFormat> {
    if stsd.len() < 16 {
        return None;
    }
    let entry_count = read_u32_be(stsd, 4)?;
    let mut pos = 8usize;
    for _ in 0..entry_count {
        if pos + 8 > stsd.len() {
            break;
        }
        let entry_size = read_u32_be(stsd, pos)? as usize;
        if entry_size < 8 || pos + entry_size > stsd.len() {
            break;
        }
        let entry_type = &stsd[pos + 4..pos + 8];
        if entry_type == b"alac" {
            // AudioSampleEntry body has 28 bytes after the 8-byte header (total 36 bytes before child atoms).
            let mut inner = pos + 36;
            while inner + 8 <= pos + entry_size {
                let child_size = read_u32_be(stsd, inner)? as usize;
                if child_size < 8 || inner + child_size > pos + entry_size {
                    break;
                }
                if &stsd[inner + 4..inner + 8] == b"alac" && child_size >= 28 {
                    let bit_depth = stsd[inner + 17];
                    let sample_rate = read_u32_be(stsd, inner + 32)?;
                    if matches!(bit_depth, 16 | 20 | 24 | 32) && sample_rate > 0 {
                        return Some(Mp4AlacFormat {
                            bit_depth,
                            sample_rate,
                        });
                    }
                }
                inner += child_size;
            }
        }
        pos += entry_size;
    }
    None
}

pub fn read_mp4_alac_format(path: &Path) -> Result<Option<Mp4AlacFormat>> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();
    let Some((moov_s, moov_e)) = find_iso_box(&mut file, 0, file_size, b"moov")? else {
        return Ok(None);
    };

    let mut offset = moov_s;
    while offset + 8 <= moov_e {
        let Some((trak_s, trak_e)) = find_iso_box(&mut file, offset, moov_e, b"trak")? else {
            break;
        };
        if let Some((mdia_s, mdia_e)) = find_iso_box(&mut file, trak_s, trak_e, b"mdia")?
            && let Some((minf_s, minf_e)) = find_iso_box(&mut file, mdia_s, mdia_e, b"minf")?
            && let Some((stbl_s, stbl_e)) = find_iso_box(&mut file, minf_s, minf_e, b"stbl")?
            && let Some((stsd_s, stsd_e)) = find_iso_box(&mut file, stbl_s, stbl_e, b"stsd")?
        {
            let len = (stsd_e - stsd_s).min(64 * 1024) as usize;
            let mut buf = vec![0u8; len];
            if read_exact_at(&mut file, stsd_s, &mut buf)? == len
                && let Some(alac) = parse_stsd_alac(&buf)
            {
                return Ok(Some(alac));
            }
        }
        offset = trak_e;
    }
    Ok(None)
}

/// Parses an ID3v2 byte slice via `lofty`'s MPEG reader by appending two minimal
/// MPEG-1 Layer III 128kbps/44.1kHz frames so header sync validation passes cleanly.
pub fn parse_id3v2_blob(id3_bytes: &[u8]) -> Result<Id3v2Tag> {
    if !id3_bytes.starts_with(b"ID3") || id3_bytes.len() < 10 {
        return Err(MediaError::InvalidInput("Missing ID3v2 header".to_string()));
    }
    let mut padded = Vec::with_capacity(id3_bytes.len() + 417 * 2);
    padded.extend_from_slice(id3_bytes);
    for _ in 0..2 {
        let mut frame = [0u8; 417];
        frame[0] = 0xFF;
        frame[1] = 0xFB;
        frame[2] = 0x90;
        frame[3] = 0x00;
        padded.extend_from_slice(&frame);
    }
    let mut cursor = Cursor::new(padded);
    let mpeg = MpegFile::read_from(&mut cursor, ParseOptions::new().read_properties(false))
        .map_err(|e| MediaError::Tag {
            path: Path::new("<id3v2>").to_path_buf(),
            message: e.to_string(),
        })?;
    mpeg.id3v2().cloned().ok_or_else(|| MediaError::Tag {
        path: Path::new("<id3v2>").to_path_buf(),
        message: "No ID3v2 tag found in container payload".to_string(),
    })
}

pub fn dump_id3v2_blob(tag: &Id3v2Tag) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    tag.dump_to(&mut out, WriteOptions::default())
        .map_err(|e| MediaError::TagWrite(e.to_string()))?;
    Ok(out)
}

pub fn read_dsf_metadata(path: &Path) -> Result<Option<DsdContainerInfo>> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();
    if file_size < 80 {
        return Ok(None);
    }
    let mut hdr = [0u8; 80];
    if read_exact_at(&mut file, 0, &mut hdr)? < 80 {
        return Ok(None);
    }
    if &hdr[0..4] != b"DSD " || &hdr[28..32] != b"fmt " {
        return Ok(None);
    }
    let metadata_offset = read_u64_le(&hdr, 20).unwrap_or(0);
    let channels = read_u32_le(&hdr, 52).and_then(|c| u16::try_from(c).ok());
    let sample_rate = read_u32_le(&hdr, 56);
    let sample_count = read_u64_le(&hdr, 64);

    let duration_seconds = match (sample_count, sample_rate) {
        (Some(sc), Some(sr)) if sc > 0 && sr > 0 => Some(sc as f64 / f64::from(sr)),
        _ => None,
    };

    let mut id3v2_tag = None;
    if metadata_offset >= 80 && metadata_offset < file_size {
        let len = (file_size - metadata_offset).min(32 * 1024 * 1024) as usize;
        let mut blob = vec![0u8; len];
        if read_exact_at(&mut file, metadata_offset, &mut blob)? == len {
            id3v2_tag = parse_id3v2_blob(&blob).ok();
        }
    }

    Ok(Some(DsdContainerInfo {
        format_name: "DSF",
        sample_rate,
        channels,
        bit_depth: 1,
        duration_seconds,
        id3v2_tag,
    }))
}

pub fn write_dsf_id3v2_tag(path: &Path, tag: &Id3v2Tag) -> Result<()> {
    let mut data = fs::read(path)?;
    if data.len() < 80 || &data[0..4] != b"DSD " || &data[28..32] != b"fmt " {
        return Err(MediaError::Tag {
            path: path.to_path_buf(),
            message: "Invalid DSF header".to_string(),
        });
    }
    let existing_meta_offset = read_u64_le(&data, 20).unwrap_or(0) as usize;
    let body_end = if existing_meta_offset >= 80
        && existing_meta_offset <= data.len()
        && data[existing_meta_offset..].starts_with(b"ID3")
    {
        existing_meta_offset
    } else {
        data.len()
    };
    data.truncate(body_end);

    let id3_bytes = dump_id3v2_blob(tag)?;
    let new_meta_offset = if id3_bytes.is_empty() {
        0u64
    } else {
        let off = data.len() as u64;
        data.extend_from_slice(&id3_bytes);
        off
    };
    let total_size = data.len() as u64;
    data[12..20].copy_from_slice(&total_size.to_le_bytes());
    data[20..28].copy_from_slice(&new_meta_offset.to_le_bytes());

    let mut out = File::create(path)?;
    out.write_all(&data)?;
    out.sync_all()?;
    Ok(())
}

pub fn read_dff_metadata(path: &Path) -> Result<Option<DsdContainerInfo>> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();
    if file_size < 16 {
        return Ok(None);
    }
    let mut hdr = [0u8; 16];
    if read_exact_at(&mut file, 0, &mut hdr)? < 16 {
        return Ok(None);
    }
    if &hdr[0..4] != b"FRM8" || &hdr[12..16] != b"DSD " {
        return Ok(None);
    }

    let form_size = read_u64_be(&hdr, 4).unwrap_or(0);
    let container_end = 12u64.saturating_add(form_size).min(file_size);

    let mut sample_rate = None;
    let mut channels = None;
    let mut audio_bytes = 0u64;
    let mut id3v2_tag = None;

    let mut offset = 16u64;
    while offset + 12 <= container_end {
        let mut ch = [0u8; 12];
        if read_exact_at(&mut file, offset, &mut ch)? < 12 {
            break;
        }
        let cid: [u8; 4] = ch[0..4].try_into().unwrap_or([0; 4]);
        let csize = u64::from_be_bytes([ch[4], ch[5], ch[6], ch[7], ch[8], ch[9], ch[10], ch[11]]);
        let payload_start = offset + 12;
        let payload_end = payload_start.saturating_add(csize).min(container_end);

        match &cid {
            b"PROP" => {
                if csize >= 4 && csize <= MAX_WAVE_SCAN_BYTES {
                    let mut pbuf = vec![0u8; csize as usize];
                    if read_exact_at(&mut file, payload_start, &mut pbuf)? == pbuf.len()
                        && pbuf.starts_with(b"SND ")
                    {
                        let mut sub = 4usize;
                        while sub + 12 <= pbuf.len() {
                            let sid = &pbuf[sub..sub + 4];
                            let ssize = read_u64_be(&pbuf, sub + 4).unwrap_or(0) as usize;
                            let spay = sub + 12;
                            if spay + ssize > pbuf.len() {
                                break;
                            }
                            if sid == b"FS  " && ssize >= 4 {
                                sample_rate = read_u32_be(&pbuf, spay);
                            } else if sid == b"CHNL" && ssize >= 2 {
                                channels = read_u16_be(&pbuf, spay);
                            }
                            sub = spay + ssize + (ssize % 2);
                        }
                    }
                }
            }
            b"DSD " | b"DST " => {
                audio_bytes = audio_bytes.saturating_add(csize);
            }
            b"ID3 " => {
                let len = csize.min(32 * 1024 * 1024) as usize;
                let mut blob = vec![0u8; len];
                if read_exact_at(&mut file, payload_start, &mut blob)? == len {
                    id3v2_tag = parse_id3v2_blob(&blob).ok();
                }
            }
            _ => {}
        }

        let padded = csize + (csize % 2);
        let next = payload_end.max(payload_start.saturating_add(padded));
        if next <= offset {
            break;
        }
        offset = next;
    }

    if id3v2_tag.is_none() && container_end + 10 <= file_size {
        let len = (file_size - container_end).min(32 * 1024 * 1024) as usize;
        let mut blob = vec![0u8; len];
        if read_exact_at(&mut file, container_end, &mut blob)? == len && blob.starts_with(b"ID3") {
            id3v2_tag = parse_id3v2_blob(&blob).ok();
        }
    }

    let duration_seconds = match (audio_bytes, sample_rate, channels) {
        (bytes, Some(sr), Some(ch)) if bytes > 0 && sr > 0 && ch > 0 => {
            Some((bytes as f64 * 8.0) / (f64::from(sr) * f64::from(ch)))
        }
        _ => None,
    };

    Ok(Some(DsdContainerInfo {
        format_name: "DFF",
        sample_rate,
        channels,
        bit_depth: 1,
        duration_seconds,
        id3v2_tag,
    }))
}

pub fn write_dff_id3v2_tag(path: &Path, tag: &Id3v2Tag) -> Result<()> {
    let data = fs::read(path)?;
    if data.len() < 16 || &data[0..4] != b"FRM8" || &data[12..16] != b"DSD " {
        return Err(MediaError::Tag {
            path: path.to_path_buf(),
            message: "Invalid DFF header".to_string(),
        });
    }
    let form_size = read_u64_be(&data, 4).unwrap_or(0) as usize;
    let container_end = 12usize.saturating_add(form_size).min(data.len());

    let mut rebuilt = Vec::with_capacity(data.len() + 4096);
    rebuilt.extend_from_slice(&data[0..16]);

    let mut offset = 16usize;
    while offset + 12 <= container_end {
        let cid = &data[offset..offset + 4];
        let csize = read_u64_be(&data, offset + 4).unwrap_or(0) as usize;
        let payload_start = offset + 12;
        let padded = csize + (csize % 2);
        let chunk_end = payload_start.saturating_add(padded).min(container_end);
        if cid != b"ID3 " {
            rebuilt.extend_from_slice(&data[offset..chunk_end]);
        }
        if chunk_end <= offset {
            break;
        }
        offset = chunk_end;
    }

    let id3_bytes = dump_id3v2_blob(tag)?;
    if !id3_bytes.is_empty() {
        rebuilt.extend_from_slice(b"ID3 ");
        rebuilt.extend_from_slice(&(id3_bytes.len() as u64).to_be_bytes());
        rebuilt.extend_from_slice(&id3_bytes);
        if id3_bytes.len() % 2 == 1 {
            rebuilt.push(0);
        }
    }

    let new_form_size = (rebuilt.len() - 12) as u64;
    rebuilt[4..12].copy_from_slice(&new_form_size.to_be_bytes());

    let mut out = File::create(path)?;
    out.write_all(&rebuilt)?;
    out.sync_all()?;
    Ok(())
}

fn json_val_to_i64(val: &serde_json::Value) -> Option<i64> {
    if let Some(n) = val.as_i64() {
        return Some(n);
    }
    if let Some(f) = val.as_f64()
        && f.is_finite()
        && f.fract() == 0.0
    {
        return Some(f as i64);
    }
    if let Some(s) = val.as_str() {
        return s.trim().parse::<i64>().ok();
    }
    None
}

fn parse_ncm_artist_entries(items: &[serde_json::Value]) -> Vec<NcmArtistRef> {
    let mut artists = Vec::new();
    for item in items {
        let Some(pair) = item.as_array() else {
            continue;
        };
        let Some(name) = pair.first().and_then(|v| v.as_str()).map(str::trim) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let id = pair.get(1).and_then(json_val_to_i64).filter(|&n| n > 0);
        artists.push(NcmArtistRef {
            id,
            name: name.to_string(),
        });
        if artists.len() >= 64 {
            break;
        }
    }
    artists
}

pub fn decode_ncm_comment_identity(comment: &str) -> Option<NcmFileIdentity> {
    let trimmed = comment.trim();
    if !trimmed.starts_with(NCM_COMMENT_PREFIX) {
        return None;
    }
    let payload_b64 = trimmed[NCM_COMMENT_PREFIX.len()..].trim();
    if payload_b64.is_empty() {
        return None;
    }
    let cipher_bytes = BASE64_STANDARD.decode(payload_b64).ok()?;
    if cipher_bytes.is_empty() || !cipher_bytes.len().is_multiple_of(16) {
        return None;
    }
    let decrypted = Aes128EcbDec::new(&NCM_COMMENT_KEY.into())
        .decrypt_padded_vec::<Pkcs7>(&cipher_bytes)
        .ok()?;
    let decoded = String::from_utf8(decrypted).ok()?;
    let json_str = decoded.strip_prefix("music:")?;
    let raw: RawNcmPayload = serde_json::from_str(json_str).ok()?;
    let music_id = json_val_to_i64(&raw.music_id).filter(|&n| n > 0)?;
    let album_id = raw
        .album_id
        .as_ref()
        .and_then(json_val_to_i64)
        .filter(|&n| n > 0);
    let music_name = raw
        .music_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let album = raw
        .album
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let duration_ms = raw
        .duration
        .as_ref()
        .and_then(json_val_to_i64)
        .filter(|&n| n > 0)
        .map(|n| n as u64);
    let artists = raw
        .artist
        .as_deref()
        .map(parse_ncm_artist_entries)
        .unwrap_or_default();

    Some(NcmFileIdentity {
        music_id,
        album_id,
        music_name,
        album,
        duration_ms,
        artists,
    })
}

fn norm_compare(s: Option<&str>) -> String {
    let Some(s) = s else {
        return String::new();
    };
    s.nfkc()
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn norm_artist_set(raw: &str) -> String {
    norm_compare(Some(raw))
}

fn names_roughly_match(left: &str, right: &str) -> bool {
    left == right || left.contains(right) || right.contains(left)
}

pub fn ncm_file_tag_matches(
    ncm: &NcmFileIdentity,
    tag_title: Option<&str>,
    tag_artist: Option<&str>,
    tag_duration_seconds: Option<f64>,
) -> bool {
    let ncm_title = norm_compare(ncm.music_name.as_deref());
    let file_title = norm_compare(tag_title);
    if !ncm_title.is_empty()
        && !file_title.is_empty()
        && !names_roughly_match(&ncm_title, &file_title)
    {
        return false;
    }

    let ncm_artists: Vec<String> = ncm
        .artists
        .iter()
        .map(|a| norm_artist_set(&a.name))
        .filter(|s| !s.is_empty())
        .collect();
    let file_artist = norm_compare(tag_artist);
    if !ncm_artists.is_empty()
        && !file_artist.is_empty()
        && !ncm_artists
            .iter()
            .any(|a| names_roughly_match(a, &file_artist))
    {
        return false;
    }

    if let (Some(ncm_ms), Some(dur_s)) = (ncm.duration_ms, tag_duration_seconds)
        && dur_s.is_finite()
        && dur_s > 0.0
        && (ncm_ms as f64 - dur_s * 1000.0).abs() > 2000.0
    {
        return false;
    }

    !ncm_title.is_empty() || !ncm_artists.is_empty()
}
