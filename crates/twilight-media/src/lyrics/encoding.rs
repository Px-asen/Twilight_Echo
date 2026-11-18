//! Lossless lyrics byte decoding (`UTF-8 BOM -> UTF-8 -> 4-byte GB18030 -> GBK -> GB18030`).

use encoding_rs::{GB18030, GBK, UTF_8};
use serde::{Deserialize, Serialize};

use crate::cue::contains_gb18030_four_byte_sequence;
use crate::error::{MediaError, Result};

pub const MAX_LYRICS_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LyricsEncoding {
    Utf8Bom,
    Utf8,
    Gb18030,
    Gbk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedLyrics {
    pub text: String,
    pub encoding: LyricsEncoding,
}

pub fn decode_lyrics(bytes: &[u8]) -> Result<DecodedLyrics> {
    if bytes.len() > MAX_LYRICS_BYTES {
        return Err(MediaError::LimitExceeded(
            "Lyrics payload exceeds 1 MiB limit".into(),
        ));
    }

    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        if let Some(s) = UTF_8.decode_without_bom_handling_and_without_replacement(rest) {
            return Ok(DecodedLyrics {
                text: s.into_owned(),
                encoding: LyricsEncoding::Utf8Bom,
            });
        }
        return Err(MediaError::Encoding(
            "Lyrics payload has invalid UTF-8 after BOM".into(),
        ));
    }

    if let Some(s) = UTF_8.decode_without_bom_handling_and_without_replacement(bytes) {
        return Ok(DecodedLyrics {
            text: s.into_owned(),
            encoding: LyricsEncoding::Utf8,
        });
    }

    if contains_gb18030_four_byte_sequence(bytes) {
        let (s, _, had_err) = GB18030.decode(bytes);
        if had_err {
            return Err(MediaError::Encoding("Invalid GB18030 lyrics bytes".into()));
        }
        return Ok(DecodedLyrics {
            text: s.into_owned(),
            encoding: LyricsEncoding::Gb18030,
        });
    }

    if let Some(s) = GBK.decode_without_bom_handling_and_without_replacement(bytes) {
        return Ok(DecodedLyrics {
            text: s.into_owned(),
            encoding: LyricsEncoding::Gbk,
        });
    }

    let (s, _, _) = GB18030.decode(bytes);
    Ok(DecodedLyrics {
        text: s.into_owned(),
        encoding: LyricsEncoding::Gb18030,
    })
}
