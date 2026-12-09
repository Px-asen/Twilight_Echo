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

    let gb18030 = || {
        GB18030
            .decode_without_bom_handling_and_without_replacement(bytes)
            .map(|text| DecodedLyrics {
                text: text.into_owned(),
                encoding: LyricsEncoding::Gb18030,
            })
    };
    if contains_gb18030_four_byte_sequence(bytes)
        && let Some(decoded) = gb18030()
    {
        return Ok(decoded);
    }
    if let Some(text) = GBK.decode_without_bom_handling_and_without_replacement(bytes) {
        return Ok(DecodedLyrics {
            text: text.into_owned(),
            encoding: LyricsEncoding::Gbk,
        });
    }
    gb18030().ok_or_else(|| {
        MediaError::Encoding(
            "Unsupported or malformed lyrics encoding (expected UTF-8, GBK, or GB18030)".into(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn import_does_not_sniff_utf16_as_gb18030_or_replace_invalid_bytes() {
        assert!(decode_lyrics(&[0xff, 0xfe, 0x5b, 0x00, 0x30, 0x00]).is_err());
        assert!(decode_lyrics(&[0x81]).is_err());
        assert_eq!(decode_lyrics(&[0x94, 0x39, 0xfc, 0x36]).unwrap().text, "😀");
        assert_eq!(
            decode_lyrics(b"\xef\xbb\xbf[00:01]Rain").unwrap().encoding,
            LyricsEncoding::Utf8Bom
        );
    }
}
