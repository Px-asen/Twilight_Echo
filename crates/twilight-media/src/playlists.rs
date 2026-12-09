//! External playlist parser (`m3u`, `m3u8`, `pls`, `xspf`, `wpl`, `asx`, `wax`,
//! `kgl`, Apple XML `plist`, `csv`, `tsv`, `txt`), 5-format pure-Rust exporter
//! (`m3u`, `m3u8`, `pls`, `xspf`, `csv`), and portable path suffix resolution.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use encoding_rs::{BIG5, Encoding, GB18030, SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use quick_xml::events::{BytesRef, Event};
use quick_xml::{Reader, XmlVersion};
use regex::Regex;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{MediaError, Result};

pub const EXTERNAL_PLAYLIST_MAX_ENTRIES: usize = 20_000;
pub const EXTERNAL_PLAYLIST_MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportPlatform {
    Ncm,
    Qq,
    Kugou,
    Kuwo,
    Qishui,
    Bili,
    Ytm,
    Spotify,
    Apple,
    Tidal,
    Deezer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSong {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isrc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<ImportPlatform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform_id: Option<String>,
    #[serde(default)]
    pub locations: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedPlaylistImport {
    pub name: String,
    pub songs: Vec<ImportSong>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistImportSource {
    pub kind: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistImportDocument {
    pub name: String,
    pub songs: Vec<ImportSong>,
    pub source: PlaylistImportSource,
    pub warnings: Vec<String>,
    pub complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlists: Option<Vec<NamedPlaylistImport>>,
}

/// Normalizes paths to backslash form with collapsed separators; lowercases
/// Windows drive-rooted paths (`D:\...`) while preserving POSIX/UNC case.
pub fn normalize_portable_library_path(file_path: &str) -> String {
    let backslash_only = file_path.replace('/', "\\");
    let mut normalized = String::with_capacity(backslash_only.len());
    let mut prev_sep = false;
    for ch in backslash_only.chars() {
        if ch == '\\' {
            if !prev_sep {
                normalized.push('\\');
            }
            prev_sep = true;
        } else {
            prev_sep = false;
            normalized.push(ch);
        }
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        normalized.to_lowercase()
    } else {
        normalized
    }
}

/// Reverses a normalized path by Unicode scalar values for suffix-prefix matching.
pub fn reverse_playlist_path(path: &str) -> String {
    path.chars().rev().collect()
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let even_len = bytes.len() & !1;
    let units: Vec<u16> = bytes[..even_len]
        .chunks_exact(2)
        .map(|c| {
            if little_endian {
                u16::from_le_bytes([c[0], c[1]])
            } else {
                u16::from_be_bytes([c[0], c[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

fn extract_xml_declared_encoding(bytes: &[u8]) -> Option<String> {
    let probe_len = bytes.len().min(256);
    let ascii: String = bytes[..probe_len]
        .iter()
        .map(|&b| if b.is_ascii() { b as char } else { ' ' })
        .collect();
    let re = Regex::new(r#"(?i)<\?xml[^>]*encoding\s*=\s*["']([^"']+)["']"#).ok()?;
    let caps = re.captures(&ascii)?;
    Some(caps[1].trim().to_ascii_lowercase())
}

pub fn decode_playlist_bytes(bytes: &[u8], extension: &str) -> Result<String> {
    if bytes.len() > EXTERNAL_PLAYLIST_MAX_BYTES {
        return Err(MediaError::LimitExceeded(
            "Playlist file exceeds 8 MiB limit".into(),
        ));
    }

    if bytes.starts_with(&[0xFF, 0xFE]) {
        let decoded = decode_utf16(&bytes[2..], true)
            .trim_start_matches('\u{FEFF}')
            .to_string();
        if decoded.contains('\0') {
            return Err(MediaError::Encoding(
                "Playlist file contains binary NUL bytes".into(),
            ));
        }
        return Ok(decoded);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let decoded = decode_utf16(&bytes[2..], false)
            .trim_start_matches('\u{FEFF}')
            .to_string();
        if decoded.contains('\0') {
            return Err(MediaError::Encoding(
                "Playlist file contains binary NUL bytes".into(),
            ));
        }
        return Ok(decoded);
    }

    if bytes.contains(&0) {
        return Err(MediaError::Encoding(
            "Playlist file contains binary NUL bytes".into(),
        ));
    }

    if let Some(decl) = extract_xml_declared_encoding(bytes) {
        let enc: Option<&'static Encoding> = match decl.as_str() {
            "utf-8" | "utf8" => Some(UTF_8),
            "utf-16" | "utf-16le" | "utf16le" => Some(UTF_16LE),
            "utf-16be" | "utf16be" => Some(UTF_16BE),
            "gbk" | "gb2312" | "gb18030" => Some(GB18030),
            "big5" => Some(BIG5),
            "shift_jis" | "shift-jis" | "sjis" => Some(SHIFT_JIS),
            "windows-1252" | "iso-8859-1" | "latin1" => Some(WINDOWS_1252),
            _ => Encoding::for_label(decl.as_bytes()),
        };
        if let Some(encoding) = enc {
            let (s, _, had_err) = encoding.decode(bytes);
            if !had_err {
                let decoded = s.trim_start_matches('\u{FEFF}').to_string();
                if decoded.contains('\0') {
                    return Err(MediaError::Encoding(
                        "Playlist file contains binary NUL bytes".into(),
                    ));
                }
                return Ok(decoded);
            }
        }
    }

    let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Some(utf8) = UTF_8.decode_without_bom_handling_and_without_replacement(trimmed) {
        return Ok(utf8.into_owned());
    }

    if extension.eq_ignore_ascii_case("m3u8") {
        return Err(MediaError::Encoding(
            "M3U8 playlist must be valid UTF-8".into(),
        ));
    }

    let (gb, _, _) = GB18030.decode(trimmed);
    let decoded = gb.into_owned();
    if decoded.contains('\0') {
        return Err(MediaError::Encoding(
            "Playlist file contains binary NUL bytes".into(),
        ));
    }
    Ok(decoded)
}

fn check_xml_safety(raw: &str) -> Result<()> {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<!entity") {
        return Err(MediaError::Playlist(
            "External XML playlist cannot declare custom DOCTYPE or ENTITY".into(),
        ));
    }
    Ok(())
}

fn resolve_file_uri(value: &str) -> Option<String> {
    if !value
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
    {
        return None;
    }
    let after = &value[7..];
    let local_part = if after.starts_with('/') {
        Some(after)
    } else if after
        .get(..10)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("localhost/"))
    {
        Some(&after[9..])
    } else {
        None
    };

    if let Some(local_raw) = local_part {
        let decoded = if let Ok(url) = Url::parse(value) {
            url_percent_decode(url.path())
        } else {
            url_percent_decode(local_raw)
        };
        if decoded.len() >= 3
            && decoded.as_bytes()[0] == b'/'
            && decoded.as_bytes()[1].is_ascii_alphabetic()
            && decoded.as_bytes()[2] == b':'
        {
            return Some(decoded[1..].replace('/', "\\"));
        }
        return Some(decoded);
    }

    // UNC file URI: `file://host/share/path` -> `//host/share/path` with percent-decoding.
    let unc_decoded = if let Ok(url) = Url::parse(value) {
        let host = after
            .split_once('/')
            .map(|(h, _)| url_percent_decode(h))
            .or_else(|| url.host_str().map(str::to_string))
            .unwrap_or_default();
        let path = url_percent_decode(url.path());
        format!("//{host}{path}")
    } else {
        format!("//{}", url_percent_decode(after))
    };
    Some(unc_decoded)
}

fn resolve_location(raw_value: &str, base_path: Option<&Path>) -> String {
    let value = raw_value.trim();
    if value.is_empty() {
        return String::new();
    }

    if let Some(resolved) = resolve_file_uri(value) {
        return resolved;
    }

    let lower = value.to_ascii_lowercase();
    if (lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("spotify:")
        || lower.starts_with("smb://"))
        && !lower.starts_with("file:")
    {
        return value.to_string();
    }

    let is_windows_abs = value.len() >= 2
        && value.as_bytes()[0].is_ascii_alphabetic()
        && value.as_bytes()[1] == b':';
    if is_windows_abs || value.starts_with("\\\\") || value.starts_with('/') {
        return value.to_string();
    }

    if let Some(base) = base_path {
        let dir = base.parent().unwrap_or_else(|| Path::new(""));
        let dir_str = dir.to_string_lossy();
        let is_win_base = dir_str.len() >= 2
            && dir_str.as_bytes()[0].is_ascii_alphabetic()
            && dir_str.as_bytes()[1] == b':';
        if is_win_base {
            let joined = format!(
                "{}\\{}",
                dir_str.trim_end_matches(['\\', '/']),
                value.replace('/', "\\")
            );
            return normalize_relative_dot_segments(&joined, '\\');
        }
        let joined = dir.join(value);
        return normalize_relative_dot_segments(&joined.to_string_lossy(), '/');
    }

    value.to_string()
}

fn normalize_relative_dot_segments(path: &str, sep: char) -> String {
    let replaced = path.replace(['/', '\\'], "/");
    let mut prefix = String::new();
    let rest = if replaced.len() >= 2
        && replaced.as_bytes()[0].is_ascii_alphabetic()
        && replaced.as_bytes()[1] == b':'
    {
        prefix.push_str(&replaced[..2]);
        &replaced[2..]
    } else {
        replaced.as_str()
    };

    let absolute = rest.starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if !stack.is_empty() && stack.last() != Some(&"..") {
                    stack.pop();
                } else if !absolute {
                    stack.push("..");
                }
            }
            other => stack.push(other),
        }
    }

    let mut out = prefix;
    if absolute {
        out.push(sep);
    }
    let sep_str = sep.to_string();
    out.push_str(&stack.join(&sep_str));
    out
}

fn url_percent_decode(input: &str) -> String {
    let mut bytes = Vec::with_capacity(input.len());
    let raw = input.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let (Some(hi), Some(lo)) = (hex_val(raw[i + 1]), hex_val(raw[i + 2]))
        {
            bytes.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        bytes.push(raw[i]);
        i += 1;
    }
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn detect_spotify_id(location: &str) -> Option<(ImportPlatform, String)> {
    let re =
        Regex::new(r"(?:spotify:track:|https://open\.spotify\.com/track/)([A-Za-z0-9]+)").ok()?;
    let caps = re.captures(location)?;
    Some((ImportPlatform::Spotify, caps[1].to_string()))
}

fn split_extinf_display(display: &str) -> (Option<String>, String) {
    let trimmed = display.trim();
    if let Some((artist, title)) = trimmed.split_once(" - ") {
        let a = artist.trim();
        let t = title.trim();
        if !a.is_empty() && !t.is_empty() {
            return (Some(a.to_string()), t.to_string());
        }
    }
    (None, trimmed.to_string())
}

fn make_song(
    location: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    duration: Option<f64>,
    isrc: Option<String>,
    base_path: Option<&Path>,
) -> ImportSong {
    let resolved = location
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| resolve_location(s, base_path));
    let spotify = resolved.as_deref().and_then(detect_spotify_id);
    let fallback_title = title.filter(|s| !s.is_empty()).or_else(|| {
        resolved.as_deref().and_then(|loc| {
            Path::new(&loc.replace('\\', "/"))
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
        })
    });

    ImportSong {
        title: fallback_title,
        artist: artist.filter(|s| !s.is_empty()),
        album: album.filter(|s| !s.is_empty()),
        duration: duration.filter(|d| d.is_finite() && *d > 0.0),
        isrc: isrc.filter(|s| !s.is_empty()),
        platform: spotify.as_ref().map(|(p, _)| *p),
        platform_id: spotify.map(|(_, id)| id),
        locations: resolved.into_iter().collect(),
        unavailable_reason: None,
    }
}

fn push_bounded(songs: &mut Vec<ImportSong>, song: ImportSong) -> Result<()> {
    if songs.len() >= EXTERNAL_PLAYLIST_MAX_ENTRIES {
        return Err(MediaError::LimitExceeded(
            "Playlist exceeds 20,000 entries limit".into(),
        ));
    }
    songs.push(song);
    Ok(())
}

fn parse_m3u(
    text: &str,
    base_path: Option<&Path>,
    default_name: &str,
) -> Result<PlaylistImportDocument> {
    let mut name = default_name.to_string();
    let mut songs = Vec::new();
    let mut pending_duration: Option<f64> = None;
    let mut pending_artist: Option<String> = None;
    let mut pending_title: Option<String> = None;
    let mut pending_album: Option<String> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(upper) = line.get(..7)
            && upper.eq_ignore_ascii_case("#EXT-X-")
        {
            return Err(MediaError::Playlist(
                "HLS streaming manifests (#EXT-X-*) are not supported local playlists".into(),
            ));
        }
        if let Some(rest) = line.strip_prefix("#PLAYLIST:") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                name = trimmed.to_string();
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTALB:") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                pending_album = Some(trimmed.to_string());
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            if let Some((dur_part, display_part)) = rest.split_once(',') {
                let dur = dur_part
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .parse::<f64>()
                    .ok();
                pending_duration = dur.filter(|d| *d > 0.0);
                let (artist, title) = split_extinf_display(display_part);
                pending_artist = artist;
                pending_title = (!title.is_empty()).then_some(title);
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }

        let song = make_song(
            Some(line.to_string()),
            pending_title.take(),
            pending_artist.take(),
            pending_album.take(),
            pending_duration.take(),
            None,
            base_path,
        );
        push_bounded(&mut songs, song)?;
    }

    Ok(PlaylistImportDocument {
        name,
        total: Some(songs.len()),
        songs,
        source: PlaylistImportSource {
            kind: "file".into(),
            label: default_name.into(),
        },
        warnings: Vec::new(),
        complete: true,
        playlists: None,
    })
}

fn parse_pls(
    text: &str,
    base_path: Option<&Path>,
    default_name: &str,
) -> Result<PlaylistImportDocument> {
    let mut files: BTreeMap<usize, String> = BTreeMap::new();
    let mut titles: HashMap<usize, String> = HashMap::new();
    let mut lengths: HashMap<usize, f64> = HashMap::new();
    let mut declared_entries: Option<usize> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with('[')
            || line.starts_with('#')
            || line.starts_with(';')
        {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        let lower = key.to_ascii_lowercase();
        if lower == "numberofentries" {
            if let Ok(n) = val.parse::<usize>() {
                declared_entries = Some(n);
            }
        } else if let Some(idx_str) = lower.strip_prefix("file")
            && let Ok(idx) = idx_str.parse::<usize>()
        {
            files.insert(idx, val.to_string());
        } else if let Some(idx_str) = lower.strip_prefix("title")
            && let Ok(idx) = idx_str.parse::<usize>()
        {
            titles.insert(idx, val.to_string());
        } else if let Some(idx_str) = lower.strip_prefix("length")
            && let Ok(idx) = idx_str.parse::<usize>()
            && let Ok(secs) = val.parse::<f64>()
            && secs > 0.0
        {
            lengths.insert(idx, secs);
        }
    }

    let mut songs = Vec::new();
    for (idx, file) in files {
        let (artist, title) = match titles.get(&idx) {
            Some(raw) => {
                let (a, t) = split_extinf_display(raw);
                (a, (!t.is_empty()).then_some(t))
            }
            None => (None, None),
        };
        let song = make_song(
            Some(file),
            title,
            artist,
            None,
            lengths.get(&idx).copied(),
            None,
            base_path,
        );
        push_bounded(&mut songs, song)?;
    }

    let mut warnings = Vec::new();
    if let Some(declared) = declared_entries
        && declared != songs.len()
    {
        warnings.push(format!(
            "PLS declared NumberOfEntries={declared}, but parsed {} entries",
            songs.len()
        ));
    }

    Ok(PlaylistImportDocument {
        name: default_name.to_string(),
        total: Some(songs.len()),
        songs,
        source: PlaylistImportSource {
            kind: "file".into(),
            label: default_name.into(),
        },
        warnings,
        complete: true,
        playlists: None,
    })
}

fn attr_val(e: &quick_xml::events::BytesStart<'_>, name: &[u8]) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref().eq_ignore_ascii_case(name) {
            return attr
                .normalized_value(XmlVersion::Implicit1_0)
                .ok()
                .map(|s| s.into_owned());
        }
    }
    None
}

fn local_tag_name(bytes: &[u8]) -> String {
    let full = String::from_utf8_lossy(bytes);
    full.rsplit(':')
        .next()
        .unwrap_or(&full)
        .to_ascii_lowercase()
}

fn resolve_xml_general_ref(e: &BytesRef<'_>) -> Result<String> {
    if let Some(ch) = e
        .resolve_char_ref()
        .map_err(|err| MediaError::Xml(err.to_string()))?
    {
        return Ok(ch.to_string());
    }
    let name = e
        .decode()
        .map_err(|err| MediaError::Xml(err.to_string()))?;
    match name.as_ref() {
        "amp" => Ok("&".to_string()),
        "lt" => Ok("<".to_string()),
        "gt" => Ok(">".to_string()),
        "quot" => Ok("\"".to_string()),
        "apos" => Ok("'".to_string()),
        other => Ok(format!("&{other};")),
    }
}

fn decode_xspf_location(raw: String) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("file://")
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("spotify:")
        || lower.starts_with("smb://")
    {
        return trimmed.to_string();
    }
    url_percent_decode(trimmed)
}

fn parse_xspf(
    text: &str,
    base_path: Option<&Path>,
    default_name: &str,
) -> Result<PlaylistImportDocument> {
    check_xml_safety(text)?;
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(false);

    let mut name = default_name.to_string();
    let mut songs = Vec::new();
    let mut in_track = false;
    let mut depth = 0usize;
    let mut cur_tag = String::new();
    let mut cur_text = String::new();
    let mut title = None;
    let mut creator = None;
    let mut album = None;
    let mut location = None;
    let mut duration_ms: Option<f64> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                depth += 1;
                cur_tag = local_tag_name(e.name().as_ref());
                cur_text.clear();
                if cur_tag == "track" {
                    in_track = true;
                    title = None;
                    creator = None;
                    album = None;
                    location = None;
                    duration_ms = None;
                }
            }
            Ok(Event::Text(e)) => {
                let txt = e
                    .decode()
                    .map_err(|err| MediaError::Xml(err.to_string()))?;
                cur_text.push_str(&txt);
            }
            Ok(Event::CData(e)) => {
                let txt = e
                    .decode()
                    .map_err(|err| MediaError::Xml(err.to_string()))?;
                cur_text.push_str(&txt);
            }
            Ok(Event::GeneralRef(e)) => {
                cur_text.push_str(&resolve_xml_general_ref(&e)?);
            }
            Ok(Event::End(e)) => {
                let tag = local_tag_name(e.name().as_ref());
                let txt = cur_text.trim().to_string();
                if !txt.is_empty() {
                    if in_track {
                        match tag.as_str() {
                            "location" => location = Some(decode_xspf_location(txt)),
                            "title" => title = Some(txt),
                            "creator" => creator = Some(txt),
                            "album" => album = Some(txt),
                            "duration" => {
                                if let Ok(ms) = txt.parse::<f64>()
                                    && ms > 0.0
                                {
                                    duration_ms = Some(ms / 1000.0);
                                }
                            }
                            _ => {}
                        }
                    } else if tag == "title" && depth <= 2 {
                        name = txt;
                    }
                }
                if tag == "track" && in_track {
                    in_track = false;
                    let song = make_song(
                        location.take(),
                        title.take(),
                        creator.take(),
                        album.take(),
                        duration_ms.take(),
                        None,
                        base_path,
                    );
                    if !song.locations.is_empty() || song.title.is_some() {
                        push_bounded(&mut songs, song)?;
                    }
                }
                depth = depth.saturating_sub(1);
                cur_tag.clear();
                cur_text.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MediaError::Xml(e.to_string())),
            _ => {}
        }
    }

    Ok(PlaylistImportDocument {
        name,
        total: Some(songs.len()),
        songs,
        source: PlaylistImportSource {
            kind: "file".into(),
            label: default_name.into(),
        },
        warnings: Vec::new(),
        complete: true,
        playlists: None,
    })
}

fn parse_wpl(
    text: &str,
    base_path: Option<&Path>,
    default_name: &str,
) -> Result<PlaylistImportDocument> {
    check_xml_safety(text)?;
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(false);

    let mut name = default_name.to_string();
    let mut songs = Vec::new();
    let mut in_title = false;
    let mut cur_text = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let tag = local_tag_name(e.name().as_ref());
                if tag == "query" || tag == "queryset" {
                    return Err(MediaError::Playlist(
                        "Dynamic Windows Media smart playlists (<querySet>) are not supported"
                            .into(),
                    ));
                }
                if tag == "title" {
                    in_title = true;
                    cur_text.clear();
                }
                if tag == "media"
                    && let Some(src) = attr_val(&e, b"src")
                {
                    let song = make_song(Some(src), None, None, None, None, None, base_path);
                    push_bounded(&mut songs, song)?;
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = local_tag_name(e.name().as_ref());
                if tag == "query" || tag == "queryset" {
                    return Err(MediaError::Playlist(
                        "Dynamic Windows Media smart playlists (<querySet>) are not supported"
                            .into(),
                    ));
                }
                if tag == "media"
                    && let Some(src) = attr_val(&e, b"src")
                {
                    let song = make_song(Some(src), None, None, None, None, None, base_path);
                    push_bounded(&mut songs, song)?;
                }
            }
            Ok(Event::Text(e)) => {
                if in_title {
                    let txt = e
                        .decode()
                        .map_err(|err| MediaError::Xml(err.to_string()))?;
                    cur_text.push_str(&txt);
                }
            }
            Ok(Event::CData(e)) => {
                if in_title {
                    let txt = e
                        .decode()
                        .map_err(|err| MediaError::Xml(err.to_string()))?;
                    cur_text.push_str(&txt);
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if in_title {
                    cur_text.push_str(&resolve_xml_general_ref(&e)?);
                }
            }
            Ok(Event::End(e)) => {
                if local_tag_name(e.name().as_ref()) == "title" {
                    let txt = cur_text.trim().to_string();
                    if !txt.is_empty() {
                        name = txt;
                    }
                    in_title = false;
                    cur_text.clear();
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MediaError::Xml(e.to_string())),
            _ => {}
        }
    }

    Ok(PlaylistImportDocument {
        name,
        total: Some(songs.len()),
        songs,
        source: PlaylistImportSource {
            kind: "file".into(),
            label: default_name.into(),
        },
        warnings: Vec::new(),
        complete: true,
        playlists: None,
    })
}

fn parse_asx(
    text: &str,
    base_path: Option<&Path>,
    default_name: &str,
) -> Result<PlaylistImportDocument> {
    check_xml_safety(text)?;
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(false);

    let mut name = default_name.to_string();
    let mut songs = Vec::new();
    let mut in_entry = false;
    let mut cur_tag = String::new();
    let mut cur_text = String::new();
    let mut title = None;
    let mut author = None;
    let mut href = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                cur_tag = local_tag_name(e.name().as_ref());
                cur_text.clear();
                if cur_tag == "entryref" {
                    return Err(MediaError::Playlist(
                        "Nested ASX <entryref> playlists are not supported".into(),
                    ));
                }
                if cur_tag == "entry" {
                    in_entry = true;
                    title = None;
                    author = None;
                    href = None;
                } else if in_entry && cur_tag == "ref" {
                    href = attr_val(&e, b"href");
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = local_tag_name(e.name().as_ref());
                if tag == "entryref" {
                    return Err(MediaError::Playlist(
                        "Nested ASX <entryref> playlists are not supported".into(),
                    ));
                }
                if in_entry && tag == "ref" {
                    href = attr_val(&e, b"href");
                }
            }
            Ok(Event::Text(e)) => {
                let txt = e
                    .decode()
                    .map_err(|err| MediaError::Xml(err.to_string()))?;
                cur_text.push_str(&txt);
            }
            Ok(Event::CData(e)) => {
                let txt = e
                    .decode()
                    .map_err(|err| MediaError::Xml(err.to_string()))?;
                cur_text.push_str(&txt);
            }
            Ok(Event::GeneralRef(e)) => {
                cur_text.push_str(&resolve_xml_general_ref(&e)?);
            }
            Ok(Event::End(e)) => {
                let tag = local_tag_name(e.name().as_ref());
                let txt = cur_text.trim().to_string();
                if !txt.is_empty() {
                    if in_entry {
                        match tag.as_str() {
                            "title" => title = Some(txt),
                            "author" => author = Some(txt),
                            _ => {}
                        }
                    } else if tag == "title" {
                        name = txt;
                    }
                }
                if tag == "entry" && in_entry {
                    in_entry = false;
                    let song = make_song(
                        href.take(),
                        title.take(),
                        author.take(),
                        None,
                        None,
                        None,
                        base_path,
                    );
                    if !song.locations.is_empty() || song.title.is_some() {
                        push_bounded(&mut songs, song)?;
                    }
                }
                cur_tag.clear();
                cur_text.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MediaError::Xml(e.to_string())),
            _ => {}
        }
    }

    Ok(PlaylistImportDocument {
        name,
        total: Some(songs.len()),
        songs,
        source: PlaylistImportSource {
            kind: "file".into(),
            label: default_name.into(),
        },
        warnings: Vec::new(),
        complete: true,
        playlists: None,
    })
}

fn parse_kgl_duration(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains(':') {
        let mut acc = 0.0f64;
        for part in trimmed.split(':') {
            let n = part.trim().parse::<f64>().ok()?;
            if !n.is_finite() {
                return None;
            }
            acc = acc * 60.0 + n;
        }
        return (acc > 0.0).then_some(acc);
    }
    let val = trimmed.parse::<f64>().ok()?;
    (val.is_finite() && val > 0.0).then_some(val / 1000.0)
}

fn parse_kgl(
    text: &str,
    base_path: Option<&Path>,
    default_name: &str,
) -> Result<PlaylistImportDocument> {
    check_xml_safety(text)?;
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(false);

    let mut name = default_name.to_string();
    let mut songs = Vec::new();
    let mut in_file = false;
    let mut cur_tag = String::new();
    let mut cur_text = String::new();
    let mut file_name = None;
    let mut file_path = None;
    let mut song_name = None;
    let mut singer_name = None;
    let mut album_name = None;
    let mut duration = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                cur_tag = local_tag_name(e.name().as_ref());
                cur_text.clear();
                if cur_tag == "list"
                    && let Some(ln) = attr_val(&e, b"ListName").or_else(|| attr_val(&e, b"Name"))
                    && !ln.trim().is_empty()
                {
                    name = ln.trim().to_string();
                } else if cur_tag == "file" {
                    in_file = true;
                    file_name = None;
                    file_path = None;
                    song_name = None;
                    singer_name = None;
                    album_name = None;
                    duration = None;
                }
            }
            Ok(Event::Text(e)) => {
                if !in_file {
                    continue;
                }
                let txt = e
                    .decode()
                    .map_err(|err| MediaError::Xml(err.to_string()))?;
                cur_text.push_str(&txt);
            }
            Ok(Event::CData(e)) => {
                if !in_file {
                    continue;
                }
                let txt = e
                    .decode()
                    .map_err(|err| MediaError::Xml(err.to_string()))?;
                cur_text.push_str(&txt);
            }
            Ok(Event::GeneralRef(e)) => {
                if !in_file {
                    continue;
                }
                cur_text.push_str(&resolve_xml_general_ref(&e)?);
            }
            Ok(Event::End(e)) => {
                let tag = local_tag_name(e.name().as_ref());
                if in_file {
                    let txt = cur_text.trim().to_string();
                    if !txt.is_empty() {
                        match tag.as_str() {
                            "filename" => file_name = Some(txt),
                            "filepath" => file_path = Some(txt),
                            "songname" => song_name = Some(txt),
                            "singername" => singer_name = Some(txt),
                            "albumname" => album_name = Some(txt),
                            "duration" => {
                                duration = parse_kgl_duration(&txt);
                            }
                            _ => {}
                        }
                    }
                }
                if tag == "file" && in_file {
                    in_file = false;
                    let loc = match (file_path.as_deref(), file_name.as_deref()) {
                        (Some(p), Some(f)) => {
                            if p.ends_with('\\') || p.ends_with('/') {
                                Some(format!("{p}{f}"))
                            } else if p.to_ascii_lowercase().ends_with(&f.to_ascii_lowercase()) {
                                Some(p.to_string())
                            } else {
                                Some(format!("{p}\\{f}"))
                            }
                        }
                        (Some(p), None) => Some(p.to_string()),
                        (None, Some(f)) => Some(f.to_string()),
                        (None, None) => None,
                    };
                    let stem_source = file_name.as_deref().or_else(|| {
                        file_path
                            .as_deref()
                            .and_then(|p| p.rsplit(['/', '\\']).next())
                            .filter(|s| !s.is_empty())
                    });
                    let (fallback_artist, fallback_title, fallback_album) = match stem_source {
                        Some(f) => {
                            let normalized = f.replace('\\', "/");
                            let stem = Path::new(&normalized)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or(f);
                            let parts: Vec<&str> = stem
                                .split(" - ")
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .collect();
                            if parts.len() == 3 {
                                (
                                    Some(parts[0].to_string()),
                                    Some(parts[1].to_string()),
                                    Some(parts[2].to_string()),
                                )
                            } else {
                                let (a, t) = split_extinf_display(stem);
                                (a, (!t.is_empty()).then_some(t), None)
                            }
                        }
                        None => (None, None, None),
                    };
                    let title = song_name.take().or(fallback_title);
                    let artist = singer_name.take().or(fallback_artist);
                    let album = album_name.take().or(fallback_album);
                    let song =
                        make_song(loc, title, artist, album, duration.take(), None, base_path);
                    push_bounded(&mut songs, song)?;
                }
                cur_tag.clear();
                cur_text.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MediaError::Xml(e.to_string())),
            _ => {}
        }
    }

    Ok(PlaylistImportDocument {
        name,
        total: Some(songs.len()),
        songs,
        source: PlaylistImportSource {
            kind: "file".into(),
            label: default_name.into(),
        },
        warnings: Vec::new(),
        complete: true,
        playlists: None,
    })
}

#[derive(Debug, Clone)]
enum PlistValue {
    Dict(HashMap<String, PlistValue>),
    Array(Vec<PlistValue>),
    Str(String),
    Int(i64),
    Bool(bool),
}

impl PlistValue {
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            Self::Str(s) => s.parse().ok(),
            _ => None,
        }
    }

    fn as_dict(&self) -> Option<&HashMap<String, PlistValue>> {
        match self {
            Self::Dict(d) => Some(d),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[PlistValue]> {
        match self {
            Self::Array(a) => Some(a.as_slice()),
            _ => None,
        }
    }
}

#[derive(Debug)]
enum PlistFrame {
    Dict {
        map: HashMap<String, PlistValue>,
        pending_key: Option<String>,
    },
    Array(Vec<PlistValue>),
}

fn push_plist_val(stack: &mut [PlistFrame], root: &mut Option<PlistValue>, val: PlistValue) {
    if let Some(top) = stack.last_mut() {
        match top {
            PlistFrame::Dict { map, pending_key } => {
                if let Some(k) = pending_key.take() {
                    map.insert(k, val);
                }
            }
            PlistFrame::Array(arr) => arr.push(val),
        }
    } else {
        *root = Some(val);
    }
}

fn parse_apple_plist_xml(
    text: &str,
    base_path: Option<&Path>,
    default_name: &str,
) -> Result<PlaylistImportDocument> {
    if text.to_ascii_lowercase().contains("<!entity") {
        return Err(MediaError::Playlist(
            "XML plist cannot declare custom ENTITY definitions".into(),
        ));
    }

    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(false);

    let mut stack: Vec<PlistFrame> = Vec::new();
    let mut root: Option<PlistValue> = None;
    let mut cur_tag = String::new();
    let mut cur_text = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let tag = local_tag_name(e.name().as_ref());
                cur_tag = tag.clone();
                cur_text.clear();
                match tag.as_str() {
                    "dict" => stack.push(PlistFrame::Dict {
                        map: HashMap::new(),
                        pending_key: None,
                    }),
                    "array" => stack.push(PlistFrame::Array(Vec::new())),
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = local_tag_name(e.name().as_ref());
                match tag.as_str() {
                    "dict" => {
                        push_plist_val(&mut stack, &mut root, PlistValue::Dict(HashMap::new()))
                    }
                    "array" => push_plist_val(&mut stack, &mut root, PlistValue::Array(Vec::new())),
                    "true" => push_plist_val(&mut stack, &mut root, PlistValue::Bool(true)),
                    "false" => push_plist_val(&mut stack, &mut root, PlistValue::Bool(false)),
                    "string" => {
                        push_plist_val(&mut stack, &mut root, PlistValue::Str(String::new()))
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                let txt = e
                    .decode()
                    .map_err(|err| MediaError::Xml(err.to_string()))?;
                cur_text.push_str(&txt);
            }
            Ok(Event::CData(e)) => {
                let txt = e
                    .decode()
                    .map_err(|err| MediaError::Xml(err.to_string()))?;
                cur_text.push_str(&txt);
            }
            Ok(Event::GeneralRef(e)) => {
                cur_text.push_str(&resolve_xml_general_ref(&e)?);
            }
            Ok(Event::End(e)) => {
                let tag = local_tag_name(e.name().as_ref());
                match tag.as_str() {
                    "dict" => {
                        if let Some(PlistFrame::Dict { map, .. }) = stack.pop() {
                            push_plist_val(&mut stack, &mut root, PlistValue::Dict(map));
                        }
                    }
                    "array" => {
                        if let Some(PlistFrame::Array(arr)) = stack.pop() {
                            push_plist_val(&mut stack, &mut root, PlistValue::Array(arr));
                        }
                    }
                    "key" => {
                        if let Some(PlistFrame::Dict { pending_key, .. }) = stack.last_mut() {
                            *pending_key = Some(cur_text.trim().to_string());
                        }
                    }
                    "string" | "date" => {
                        push_plist_val(
                            &mut stack,
                            &mut root,
                            PlistValue::Str(cur_text.trim().to_string()),
                        );
                    }
                    "integer" => {
                        let n = cur_text.trim().parse::<i64>().unwrap_or(0);
                        push_plist_val(&mut stack, &mut root, PlistValue::Int(n));
                    }
                    "true" => push_plist_val(&mut stack, &mut root, PlistValue::Bool(true)),
                    "false" => push_plist_val(&mut stack, &mut root, PlistValue::Bool(false)),
                    _ => {}
                }
                cur_text.clear();
                let _ = &cur_tag;
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MediaError::Xml(e.to_string())),
            _ => {}
        }
    }

    let root_dict = root
        .as_ref()
        .and_then(PlistValue::as_dict)
        .ok_or_else(|| MediaError::Playlist("Invalid Apple XML plist root dictionary".into()))?;

    let mut tracks_by_id: HashMap<String, ImportSong> = HashMap::new();
    if let Some(tracks_dict) = root_dict.get("Tracks").and_then(PlistValue::as_dict) {
        for (id, entry) in tracks_dict {
            let Some(td) = entry.as_dict() else {
                continue;
            };
            let title = td
                .get("Name")
                .and_then(PlistValue::as_str)
                .map(str::to_string);
            let artist = td
                .get("Artist")
                .and_then(PlistValue::as_str)
                .map(str::to_string);
            let album = td
                .get("Album")
                .and_then(PlistValue::as_str)
                .map(str::to_string);
            let duration = td
                .get("Total Time")
                .and_then(PlistValue::as_int)
                .filter(|&ms| ms > 0)
                .map(|ms| ms as f64 / 1000.0);
            let loc = td
                .get("Location")
                .and_then(PlistValue::as_str)
                .map(str::to_string);
            tracks_by_id.insert(
                id.clone(),
                make_song(loc, title, artist, album, duration, None, base_path),
            );
        }
    }

    let mut named_playlists: Vec<NamedPlaylistImport> = Vec::new();
    if let Some(pl_arr) = root_dict.get("Playlists").and_then(PlistValue::as_array) {
        for pl in pl_arr {
            let Some(pd) = pl.as_dict() else {
                continue;
            };
            if pd
                .get("Master")
                .is_some_and(|v| matches!(v, PlistValue::Bool(true)))
            {
                continue;
            }
            let pl_name = pd
                .get("Name")
                .and_then(PlistValue::as_str)
                .unwrap_or(default_name)
                .to_string();
            let mut songs = Vec::new();
            if let Some(items) = pd.get("Playlist Items").and_then(PlistValue::as_array) {
                for item in items {
                    if let Some(tid) = item
                        .as_dict()
                        .and_then(|d| d.get("Track ID"))
                        .and_then(PlistValue::as_int)
                        && let Some(song) = tracks_by_id.get(&tid.to_string())
                    {
                        push_bounded(&mut songs, song.clone())?;
                    }
                }
            }
            if !songs.is_empty() {
                named_playlists.push(NamedPlaylistImport {
                    name: pl_name,
                    songs,
                });
            }
        }
    }

    if let Some(first) = named_playlists.first().cloned() {
        let doc_name = if named_playlists.len() == 1 {
            first.name.clone()
        } else {
            default_name.to_string()
        };
        return Ok(PlaylistImportDocument {
            name: doc_name,
            total: Some(first.songs.len()),
            songs: first.songs,
            source: PlaylistImportSource {
                kind: "file".into(),
                label: default_name.into(),
            },
            warnings: Vec::new(),
            complete: true,
            playlists: Some(named_playlists),
        });
    }

    let mut all_songs = Vec::new();
    for song in tracks_by_id.into_values() {
        push_bounded(&mut all_songs, song)?;
    }
    Ok(PlaylistImportDocument {
        name: default_name.to_string(),
        total: Some(all_songs.len()),
        songs: all_songs,
        source: PlaylistImportSource {
            kind: "file".into(),
            label: default_name.into(),
        },
        warnings: Vec::new(),
        complete: true,
        playlists: None,
    })
}

fn parse_csv_rows(text: &str, delimiter: char) -> Result<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            if quoted && i + 1 < chars.len() && chars[i + 1] == '"' {
                cell.push('"');
                i += 1;
            } else if quoted || cell.is_empty() {
                quoted = !quoted;
            } else {
                return Err(MediaError::Playlist("Invalid CSV quote position".into()));
            }
        } else if !quoted && (c == delimiter || c == '\n') {
            row.push(cell.trim().to_string());
            cell.clear();
            if c == '\n' {
                if row.iter().any(|s| !s.is_empty()) {
                    rows.push(row);
                    if rows.len() > EXTERNAL_PLAYLIST_MAX_ENTRIES + 1 {
                        return Err(MediaError::LimitExceeded(
                            "CSV playlist exceeds 20,000 entries".into(),
                        ));
                    }
                }
                row = Vec::new();
            }
        } else if c != '\r' || quoted {
            cell.push(c);
        }
        i += 1;
    }
    if quoted {
        return Err(MediaError::Playlist("Unclosed CSV quote".into()));
    }
    row.push(cell.trim().to_string());
    if row.iter().any(|s| !s.is_empty()) {
        rows.push(row);
    }
    Ok(rows)
}

fn normalize_col_name(raw: &str) -> String {
    raw.to_lowercase()
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '(' | ')' | '-' | '\t'))
        .collect()
}

fn parse_delimited(
    text: &str,
    delimiter: char,
    base_path: Option<&Path>,
    default_name: &str,
) -> Result<PlaylistImportDocument> {
    let mut rows = parse_csv_rows(text, delimiter)?;
    if rows.is_empty() {
        return Ok(PlaylistImportDocument {
            name: default_name.to_string(),
            songs: Vec::new(),
            source: PlaylistImportSource {
                kind: "file".into(),
                label: default_name.into(),
            },
            warnings: Vec::new(),
            complete: true,
            total: Some(0),
            playlists: None,
        });
    }
    let headers = rows.remove(0);
    if rows.len() > EXTERNAL_PLAYLIST_MAX_ENTRIES {
        return Err(MediaError::LimitExceeded(
            "Playlist exceeds 20,000 entries".into(),
        ));
    }

    let find_col = |aliases: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|h| aliases.contains(&normalize_col_name(h).as_str()))
    };

    let title_col = find_col(&[
        "title",
        "name",
        "trackname",
        "songname",
        "track",
        "song",
        "歌名",
        "歌曲名称",
        "歌曲",
    ]);
    let artist_col = find_col(&["artist", "artists", "artistname", "歌手", "艺术家"]);
    let album_col = find_col(&["album", "albumname", "专辑"]);
    let duration_col = find_col(&[
        "duration",
        "durationms",
        "trackdurationms",
        "durationseconds",
        "totaltime",
        "time",
        "时长",
    ]);
    let isrc_col = find_col(&["isrc"]);
    let location_col = find_col(&[
        "location",
        "path",
        "filepath",
        "url",
        "trackuri",
        "trackurl",
        "文件路径",
        "路径",
    ]);

    if title_col.is_none() && location_col.is_none() {
        return Err(MediaError::Playlist(
            "Unrecognized table columns; include Title or Location header".into(),
        ));
    }

    let dur_is_ms = duration_col
        .map(|idx| {
            let norm = normalize_col_name(&headers[idx]);
            norm.contains("ms") || norm == "totaltime"
        })
        .unwrap_or(false);

    let mut songs = Vec::new();
    for row in rows {
        let cell = |col: Option<usize>| -> Option<String> {
            col.and_then(|idx| row.get(idx))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let duration = cell(duration_col).and_then(|raw| {
            let mut acc = 0.0f64;
            for part in raw.split(':') {
                let n = part.trim().parse::<f64>().ok()?;
                if !n.is_finite() {
                    return None;
                }
                acc = acc * 60.0 + n;
            }
            if acc <= 0.0 {
                return None;
            }
            Some(if dur_is_ms { acc / 1000.0 } else { acc })
        });
        let song = make_song(
            cell(location_col),
            cell(title_col),
            cell(artist_col),
            cell(album_col),
            duration,
            cell(isrc_col),
            base_path,
        );
        push_bounded(&mut songs, song)?;
    }

    Ok(PlaylistImportDocument {
        name: default_name.to_string(),
        total: Some(songs.len()),
        songs,
        source: PlaylistImportSource {
            kind: "file".into(),
            label: default_name.into(),
        },
        warnings: Vec::new(),
        complete: true,
        playlists: None,
    })
}

fn parse_txt(
    text: &str,
    base_path: Option<&Path>,
    default_name: &str,
) -> Result<PlaylistImportDocument> {
    let mut songs = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let song = make_song(
            Some(line.to_string()),
            None,
            None,
            None,
            None,
            None,
            base_path,
        );
        push_bounded(&mut songs, song)?;
    }
    Ok(PlaylistImportDocument {
        name: default_name.to_string(),
        total: Some(songs.len()),
        songs,
        source: PlaylistImportSource {
            kind: "file".into(),
            label: default_name.into(),
        },
        warnings: Vec::new(),
        complete: true,
        playlists: None,
    })
}

pub fn parse_external_playlist_bytes(
    bytes: &[u8],
    file_name_or_path: &str,
    base_path: Option<&Path>,
) -> Result<PlaylistImportDocument> {
    let p = Path::new(file_name_or_path);
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "fpl" | "fplite") {
        return Err(MediaError::Playlist(
            "FPL / FPLite 暂不支持直接解析，请使用歌单文件桥接插件或导出为 M3U8".into(),
        ));
    }
    let default_name = p
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Imported Playlist");

    let text = decode_playlist_bytes(bytes, &ext)?;

    match ext.as_str() {
        "m3u" | "m3u8" => parse_m3u(&text, base_path, default_name),
        "pls" => parse_pls(&text, base_path, default_name),
        "xspf" => parse_xspf(&text, base_path, default_name),
        "wpl" => parse_wpl(&text, base_path, default_name),
        "asx" | "wax" => parse_asx(&text, base_path, default_name),
        "kgl" => parse_kgl(&text, base_path, default_name),
        "xml" | "plist" => {
            if text.to_ascii_lowercase().contains("<plist") {
                parse_apple_plist_xml(&text, base_path, default_name)
            } else if text.to_ascii_lowercase().contains("<playlist") {
                parse_xspf(&text, base_path, default_name)
            } else {
                parse_kgl(&text, base_path, default_name)
            }
        }
        "csv" => parse_delimited(&text, ',', base_path, default_name),
        "tsv" => parse_delimited(&text, '\t', base_path, default_name),
        "txt" => parse_txt(&text, base_path, default_name),
        other => Err(MediaError::Playlist(format!(
            "Unsupported external playlist format: .{other}"
        ))),
    }
}

pub fn parse_external_playlist_file(path: &Path) -> Result<PlaylistImportDocument> {
    let meta = std::fs::metadata(path)?;
    if meta.len() as usize > EXTERNAL_PLAYLIST_MAX_BYTES {
        return Err(MediaError::LimitExceeded(
            "Playlist file exceeds 8 MiB limit".into(),
        ));
    }
    let bytes = std::fs::read(path)?;
    parse_external_playlist_bytes(&bytes, &path.to_string_lossy(), Some(path))
}

// ---------------------------------------------------------------------------
// Pure-Rust 5-Format Playlist Exporter (M3U / M3U8 / PLS / XSPF / CSV)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaylistExportFormat {
    M3u,
    M3u8,
    Pls,
    Xspf,
    Csv,
}

impl PlaylistExportFormat {
    pub fn from_str_lossy(raw: &str) -> Option<Self> {
        match raw
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "m3u" => Some(Self::M3u),
            "m3u8" => Some(Self::M3u8),
            "pls" => Some(Self::Pls),
            "xspf" => Some(Self::Xspf),
            "csv" => Some(Self::Csv),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::M3u => "m3u",
            Self::M3u8 => "m3u8",
            Self::Pls => "pls",
            Self::Xspf => "xspf",
            Self::Csv => "csv",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistExportTrack {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: f64,
    pub file_path: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistExportOptions {
    pub playlist_name: String,
    pub relative_to: Option<PathBuf>,
    pub include_utf8_bom: bool,
}

const XSPF_URI_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

pub fn sanitize_playlist_filename(name: &str, format: PlaylistExportFormat) -> String {
    let trimmed = name.trim();
    let stem = if trimmed.is_empty() {
        "playlist".to_string()
    } else {
        let cleaned: String = trimmed
            .chars()
            .map(|c| {
                if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                    || c.is_control()
                {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let cleaned = cleaned.trim().trim_end_matches('.');
        if cleaned.is_empty() {
            "playlist".to_string()
        } else {
            cleaned.to_string()
        }
    };
    format!("{stem}.{}", format.extension())
}

pub fn manual_playlist_document_filename(name: &str, format: PlaylistExportFormat) -> String {
    let stem = name.replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "_");
    format!("{stem}.{}", format.extension())
}

fn has_uri_scheme(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        // Distinguish Windows drive letter (`C:\` or `C:/`) from URI schemes like `spotify:`
        if bytes.len() == 2 || bytes[2] == b'\\' || bytes[2] == b'/' {
            return false;
        }
    }
    let Some(colon) = value.find(':') else {
        return false;
    };
    if colon < 2 {
        return false;
    }
    let scheme = &value[..colon];
    scheme.as_bytes()[0].is_ascii_alphabetic()
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PortableRoot {
    Drive(u8),
    Unc(String, String),
    Posix,
    Relative,
}

fn split_portable_path(raw: &str) -> (PortableRoot, Vec<String>) {
    let slashed = raw.trim().replace('\\', "/");
    let bytes = slashed.as_bytes();

    let (root, rest) = if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'/')
    {
        (
            PortableRoot::Drive(bytes[0].to_ascii_lowercase()),
            slashed[2..].trim_start_matches('/'),
        )
    } else if let Some(after_unc) = slashed.strip_prefix("//") {
        let mut parts = after_unc.splitn(3, '/');
        let host = parts.next().unwrap_or("").to_ascii_lowercase();
        let share = parts.next().unwrap_or("").to_ascii_lowercase();
        let rem = parts.next().unwrap_or("");
        if !host.is_empty() && !share.is_empty() {
            (PortableRoot::Unc(host, share), rem)
        } else {
            (PortableRoot::Posix, slashed.trim_start_matches('/'))
        }
    } else if slashed.starts_with('/') {
        (PortableRoot::Posix, slashed.trim_start_matches('/'))
    } else {
        (PortableRoot::Relative, slashed.as_str())
    };

    let absolute = root != PortableRoot::Relative;
    let mut stack: Vec<String> = Vec::new();
    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if !stack.is_empty() && stack.last().map(String::as_str) != Some("..") {
                    stack.pop();
                } else if !absolute {
                    stack.push("..".to_string());
                }
            }
            other => stack.push(other.to_string()),
        }
    }
    (root, stack)
}

pub fn portable_or_relative_path(raw: &str, relative_to: Option<&Path>) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if has_uri_scheme(trimmed) {
        return trimmed.to_string();
    }

    let portable = trimmed.replace('\\', "/");
    let Some(base) = relative_to else {
        return portable;
    };
    let base_lossy = base.to_string_lossy();
    if base_lossy.trim().is_empty() {
        return portable;
    }

    let (target_root, target_segs) = split_portable_path(&portable);
    let (base_root, base_segs) = split_portable_path(&base_lossy);

    if target_root == PortableRoot::Relative || target_root != base_root {
        return portable;
    }

    let case_insensitive = matches!(
        target_root,
        PortableRoot::Drive(_) | PortableRoot::Unc(_, _)
    );
    let mut common = 0usize;
    while common < target_segs.len() && common < base_segs.len() {
        let same = if case_insensitive {
            target_segs[common].eq_ignore_ascii_case(&base_segs[common])
        } else {
            target_segs[common] == base_segs[common]
        };
        if !same {
            break;
        }
        common += 1;
    }

    let mut rel_parts: Vec<&str> = Vec::with_capacity(
        base_segs.len().saturating_sub(common) + target_segs.len().saturating_sub(common),
    );
    for _ in common..base_segs.len() {
        rel_parts.push("..");
    }
    for seg in &target_segs[common..] {
        rel_parts.push(seg.as_str());
    }

    if rel_parts.is_empty() {
        ".".to_string()
    } else {
        rel_parts.join("/")
    }
}

fn sanitize_single_line(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_newline = false;
    for ch in raw.chars() {
        if ch == '\0' {
            continue;
        }
        if ch == '\r' || ch == '\n' {
            if !prev_newline {
                out.push(' ');
                prev_newline = true;
            }
        } else {
            prev_newline = false;
            out.push(ch);
        }
    }
    out.trim().to_string()
}

fn format_export_display_label(track: &PlaylistExportTrack) -> String {
    let artist = sanitize_single_line(&track.artist);
    let title = sanitize_single_line(&track.title);
    match (artist.is_empty(), title.is_empty()) {
        (false, false) => format!("{artist} - {title}"),
        (true, false) => title,
        (false, true) => artist,
        (true, true) => "Unknown Track".to_string(),
    }
}

fn format_export_duration_secs(duration_sec: f64) -> i64 {
    if duration_sec.is_finite() && duration_sec > 0.0 {
        duration_sec.round() as i64
    } else {
        0
    }
}

fn format_export_duration_ms(duration_sec: f64) -> u64 {
    if duration_sec.is_finite() && duration_sec > 0.0 {
        (duration_sec * 1000.0).round().max(0.0) as u64
    } else {
        0
    }
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let code = ch as u32;
        let is_valid_xml_char = matches!(ch, '\t' | '\n' | '\r')
            || (code >= 0x20 && code != 0xFFFE && code != 0xFFFF);
        if !is_valid_xml_char {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn to_xspf_location(raw: &str, relative_to: Option<&Path>) -> Option<String> {
    let path = portable_or_relative_path(raw, relative_to);
    let path = sanitize_single_line(&path);
    if path.is_empty() {
        return None;
    }
    if has_uri_scheme(&path) {
        return Some(path);
    }

    let bytes = path.as_bytes();
    if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'/')
    {
        let drive = &path[..2];
        let rest = &path[2..];
        let encoded_rest = utf8_percent_encode(rest, XSPF_URI_ENCODE_SET).to_string();
        return Some(format!("file:///{drive}{encoded_rest}"));
    }
    if let Some(unc_rest) = path.strip_prefix("//") {
        let encoded = utf8_percent_encode(unc_rest, XSPF_URI_ENCODE_SET).to_string();
        return Some(format!("file://{encoded}"));
    }
    if path.starts_with('/') {
        let encoded = utf8_percent_encode(&path, XSPF_URI_ENCODE_SET).to_string();
        return Some(format!("file://{encoded}"));
    }

    Some(utf8_percent_encode(&path, XSPF_URI_ENCODE_SET).to_string())
}

fn csv_escape_field(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|&c| c != '\0').collect();
    if cleaned.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", cleaned.replace('"', "\"\""))
    } else {
        cleaned
    }
}

/// Byte-compatible with the ordinary playlist download. In particular, an
/// existing provider occurrence with no file path still has a document entry.
pub fn export_manual_playlist_document(
    format: PlaylistExportFormat,
    tracks: &[PlaylistExportTrack],
) -> std::result::Result<String, String> {
    let pls = match format {
        PlaylistExportFormat::Pls => true,
        PlaylistExportFormat::M3u | PlaylistExportFormat::M3u8 => false,
        _ => return Err("Manual playlist exports support M3U, M3U8 and PLS".into()),
    };
    use std::fmt::Write as _;
    let mut out = String::from(if pls { "[playlist]\r\n" } else { "#EXTM3U\r\n" });
    for (i, track) in tracks.iter().enumerate() {
        let number = i + 1;
        let path = track.file_path.replace('\\', "/");
        let label = if track.artist.is_empty() {
            track.title.clone()
        } else {
            format!("{} - {}", track.artist, track.title)
        };
        let seconds = format_export_duration_secs(track.duration_sec);
        if pls {
            write!(out, "File{number}={path}\r\nTitle{number}={label}\r\nLength{number}={seconds}\r\n").unwrap();
        } else {
            write!(out, "#EXTINF:{seconds},{label}\r\n{path}\r\n").unwrap();
        }
    }
    if pls {
        write!(out, "NumberOfEntries={}\r\nVersion=2\r\n", tracks.len()).unwrap();
    }
    Ok(out)
}

pub fn export_playlist(
    format: PlaylistExportFormat,
    tracks: &[PlaylistExportTrack],
    options: &PlaylistExportOptions,
) -> std::result::Result<String, String> {
    if tracks.len() > EXTERNAL_PLAYLIST_MAX_ENTRIES {
        return Err(format!(
            "Playlist exceeds {EXTERNAL_PLAYLIST_MAX_ENTRIES} entries limit"
        ));
    }

    let mut out = String::new();
    if options.include_utf8_bom {
        out.push('\u{FEFF}');
    }
    let rel_base = options.relative_to.as_deref();

    match format {
        PlaylistExportFormat::M3u | PlaylistExportFormat::M3u8 => {
            out.push_str("#EXTM3U\r\n");
            for track in tracks {
                let loc = sanitize_single_line(&portable_or_relative_path(&track.file_path, rel_base));
                if loc.is_empty() {
                    continue;
                }
                let secs = format_export_duration_secs(track.duration_sec);
                let label = format_export_display_label(track);
                out.push_str(&format!("#EXTINF:{secs},{label}\r\n{loc}\r\n"));
            }
        }
        PlaylistExportFormat::Pls => {
            out.push_str("[playlist]\r\n");
            let mut count = 0usize;
            for track in tracks {
                let loc = sanitize_single_line(&portable_or_relative_path(&track.file_path, rel_base));
                if loc.is_empty() {
                    continue;
                }
                count += 1;
                let label = format_export_display_label(track);
                let secs = format_export_duration_secs(track.duration_sec);
                out.push_str(&format!(
                    "File{count}={loc}\r\nTitle{count}={label}\r\nLength{count}={secs}\r\n"
                ));
            }
            out.push_str(&format!("NumberOfEntries={count}\r\nVersion=2\r\n"));
        }
        PlaylistExportFormat::Xspf => {
            out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
            out.push_str("<playlist version=\"1\" xmlns=\"http://xspf.org/ns/0/\">\n");
            let pl_title = options.playlist_name.trim();
            if !pl_title.is_empty() {
                out.push_str(&format!("  <title>{}</title>\n", xml_escape(pl_title)));
            }
            out.push_str("  <trackList>\n");
            for track in tracks {
                let location = to_xspf_location(&track.file_path, rel_base);
                let title = track.title.trim();
                let artist = track.artist.trim();
                let album = track.album.trim();
                let source = track.source.trim();
                let duration_ms = format_export_duration_ms(track.duration_sec);
                if location.is_none() && title.is_empty() {
                    continue;
                }
                out.push_str("    <track>\n");
                if let Some(loc) = location {
                    out.push_str(&format!("      <location>{}</location>\n", xml_escape(&loc)));
                }
                if !title.is_empty() {
                    out.push_str(&format!("      <title>{}</title>\n", xml_escape(title)));
                }
                if !artist.is_empty() {
                    out.push_str(&format!(
                        "      <creator>{}</creator>\n",
                        xml_escape(artist)
                    ));
                }
                if !album.is_empty() {
                    out.push_str(&format!("      <album>{}</album>\n", xml_escape(album)));
                }
                if duration_ms > 0 {
                    out.push_str(&format!("      <duration>{duration_ms}</duration>\n"));
                }
                if !source.is_empty() && !source.eq_ignore_ascii_case("local") {
                    out.push_str(&format!(
                        "      <meta rel=\"https://twilight-echo.app/source\">{}</meta>\n",
                        xml_escape(source)
                    ));
                }
                out.push_str("    </track>\n");
            }
            out.push_str("  </trackList>\n");
            out.push_str("</playlist>\n");
        }
        PlaylistExportFormat::Csv => {
            out.push_str("Title,Artist,Album,Duration,Path,Source\r\n");
            for track in tracks {
                let secs = format_export_duration_secs(track.duration_sec);
                let duration_str = if secs > 0 {
                    secs.to_string()
                } else {
                    String::new()
                };
                let loc = portable_or_relative_path(&track.file_path, rel_base);
                let row = [
                    csv_escape_field(track.title.trim()),
                    csv_escape_field(track.artist.trim()),
                    csv_escape_field(track.album.trim()),
                    duration_str,
                    csv_escape_field(&loc),
                    csv_escape_field(track.source.trim()),
                ];
                out.push_str(&row.join(","));
                out.push_str("\r\n");
            }
        }
    }

    if out.len() > EXTERNAL_PLAYLIST_MAX_BYTES {
        return Err("Exported playlist exceeds 8 MiB limit".into());
    }

    Ok(out)
}
