//! QQ Music QRC native TripleDES decrypter (`!@#)(*$%123ZXC!@!@#)(NHL`),
//! zlib inflator, XML `<QrcInfos><Lyric_1>` extractor, and word-timing parser.

use std::io::{Read, Write};
use std::sync::LazyLock;

use cipher::block_padding::{NoPadding, Pkcs7};
use cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyInit};
use des::TdesEde3;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use regex::Regex;

use crate::error::{MediaError, Result};
use crate::lyrics::{LyricWord, TimedLyricEntry};

const QRC_DES_KEY: [u8; 24] = *b"!@#)(*$%123ZXC!@!@#)(NHL";
const MAX_QRC_OUTPUT_BYTES: usize = 2 * 1024 * 1024;

type TdesEcbDec = ecb::Decryptor<TdesEde3>;
type TdesEcbEnc = ecb::Encryptor<TdesEde3>;

static QRC_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[(\d+),(\d+)\](.*)$").expect("valid regex"));
static QRC_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(.*?)\((\d+),(\d+)\)").expect("valid regex"));
static QRC_OFFSET_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\[offset:(-?\d+)\]$").expect("valid regex"));

fn decode_hex_bytes(hex_str: &str) -> Option<Vec<u8>> {
    let trimmed = hex_str.trim();
    if trimmed.is_empty() || !trimmed.len().is_multiple_of(2) {
        return None;
    }
    if !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    for pair in trimmed.as_bytes().chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)? as u8;
        let lo = (pair[1] as char).to_digit(16)? as u8;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

/// Decrypts QQ Music QRC bytes (accepting either raw 3DES+zlib binary or hex-encoded string).
pub fn decrypt_qrc_bytes(input: &[u8]) -> Result<String> {
    if let Ok(as_str) = std::str::from_utf8(input) {
        let trimmed = as_str.trim();
        if trimmed.starts_with('<') || trimmed.starts_with('[') {
            return Ok(trimmed.to_string());
        }
        if let Some(hex_bytes) = decode_hex_bytes(trimmed) {
            return decrypt_raw_qrc_cipher(&hex_bytes);
        }
    }
    decrypt_raw_qrc_cipher(input)
}

fn decrypt_raw_qrc_cipher(cipher_bytes: &[u8]) -> Result<String> {
    if cipher_bytes.is_empty() || !cipher_bytes.len().is_multiple_of(8) {
        return Err(MediaError::Crypto(
            "Invalid QRC ciphertext length (must be non-empty multiple of 8)".into(),
        ));
    }

    let decrypted = TdesEcbDec::new(&QRC_DES_KEY.into())
        .decrypt_padded_vec::<NoPadding>(cipher_bytes)
        .map_err(|e| MediaError::Crypto(format!("QRC 3DES decryption failed: {e}")))?;

    let mut decoder = ZlibDecoder::new(decrypted.as_slice());
    let mut inflated = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = decoder
            .read(&mut chunk)
            .map_err(|e| MediaError::Lyrics(format!("QRC zlib decompression failed: {e}")))?;
        if n == 0 {
            break;
        }
        if inflated.len() + n > MAX_QRC_OUTPUT_BYTES {
            return Err(MediaError::LimitExceeded(
                "Decompressed QRC lyrics exceed 2 MiB limit".into(),
            ));
        }
        inflated.extend_from_slice(&chunk[..n]);
    }

    String::from_utf8(inflated)
        .map_err(|e| MediaError::Encoding(format!("Decompressed QRC is not UTF-8: {e}")))
}

/// Encrypts QRC XML/text using zlib + TripleDES ECB (PKCS7) into hex bytes for testing/tools.
pub fn encrypt_qrc_bytes(plaintext: &str) -> Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(plaintext.as_bytes())?;
    let compressed = encoder.finish()?;
    Ok(TdesEcbEnc::new(&QRC_DES_KEY.into()).encrypt_padded_vec::<Pkcs7>(&compressed))
}

/// Extracts `LyricContent` from `<QrcInfos>...<Lyric_1 LyricType="1" LyricContent="..."/>` XML.
pub fn parse_qrc_xml(xml_or_content: &str) -> Result<String> {
    let trimmed = xml_or_content.trim();
    if !trimmed.starts_with('<') {
        return Ok(trimmed.to_string());
    }
    if trimmed.to_ascii_lowercase().contains("<!doctype")
        || trimmed.to_ascii_lowercase().contains("<!entity")
    {
        return Err(MediaError::Xml(
            "QRC XML cannot declare custom DOCTYPE or ENTITY".into(),
        ));
    }

    let mut reader = Reader::from_str(trimmed);
    reader.config_mut().trim_text(false);

    let mut lyric_content: Option<String> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if tag.starts_with("Lyric_") {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref().eq_ignore_ascii_case(b"LyricContent") {
                            let val = attr
                                .normalized_value(XmlVersion::Implicit1_0)
                                .map_err(|err| MediaError::Xml(err.to_string()))?
                                .into_owned();
                            if !val.trim().is_empty() {
                                lyric_content = Some(val);
                                break;
                            }
                        }
                    }
                    if lyric_content.is_some() {
                        break;
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MediaError::Xml(e.to_string())),
            _ => {}
        }
    }

    lyric_content.ok_or_else(|| MediaError::Lyrics("Missing LyricContent in QRC XML".into()))
}

pub fn parse_qrc_lyrics(raw_or_xml: &str) -> Result<Vec<TimedLyricEntry>> {
    let content = parse_qrc_xml(raw_or_xml)?;
    let mut offset_ms: f64 = 0.0;
    let mut entries = Vec::new();

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(ocaps) = QRC_OFFSET_RE.captures(trimmed) {
            offset_ms = ocaps[1].parse::<f64>().unwrap_or(0.0);
            continue;
        }
        let Some(caps) = QRC_LINE_RE.captures(trimmed) else {
            continue;
        };
        let line_start_ms = (caps[1].parse::<f64>().unwrap_or(0.0) + offset_ms).max(0.0);
        let line_dur_ms = caps[2].parse::<f64>().unwrap_or(0.0);
        let body = &caps[3];

        let mut words = Vec::new();
        let mut full_text = String::new();
        for wcap in QRC_WORD_RE.captures_iter(body) {
            let word_text = wcap[1].to_string();
            let w_start_ms = (wcap[2].parse::<f64>().unwrap_or(0.0) + offset_ms).max(0.0);
            let w_dur_ms = wcap[3].parse::<f64>().unwrap_or(0.0);
            full_text.push_str(&word_text);
            words.push(LyricWord {
                time: w_start_ms / 1000.0,
                end_time: Some((w_start_ms + w_dur_ms) / 1000.0),
                text: word_text,
                space_after: None,
            });
        }

        if full_text.is_empty() && !body.trim().is_empty() {
            full_text = body.trim().to_string();
        }
        if full_text.trim().is_empty() && words.is_empty() {
            continue;
        }

        entries.push(TimedLyricEntry {
            time: line_start_ms / 1000.0,
            end_time: (line_dur_ms > 0.0).then_some((line_start_ms + line_dur_ms) / 1000.0),
            text: full_text,
            words: (!words.is_empty()).then_some(words),
            translation: None,
            romanization: None,
            voice: None,
        });
    }

    entries.sort_by(|a, b| a.time.total_cmp(&b.time));
    Ok(entries)
}
