//! Shared theme asset identity, magic-byte validation, and URI helpers.

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use url::Url;

/// Supported user theme archive asset extensions.
pub const THEME_ASSET_EXTENSIONS: &[&str] = &[".jpg", ".jpeg", ".png", ".webp", ".woff2"];

/// Validated asset media kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeAssetType {
    Image,
    Font,
}

/// Validates binary magic bytes of an image or WOFF2 font matching `isThemeAssetContentValid`
/// in `src/main/themes/themeArchive.ts`.
pub fn is_valid_asset_magic_bytes(data: &[u8], extension: &str) -> bool {
    match extension.to_ascii_lowercase().as_str() {
        ".png" => data.len() >= 8 && data.starts_with(b"\x89PNG\r\n\x1a\n"),
        ".jpg" | ".jpeg" => {
            data.len() >= 3 && data[0] == 0xff && data[1] == 0xd8 && data[2] == 0xff
        }
        ".webp" => data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP",
        ".woff2" => data.len() >= 4 && &data[0..4] == b"wOF2",
        _ => false,
    }
}

/// Strict WOFF2 validation matching `diagnoseWorkshopAssetEncoding` in
/// `src/main/themes/workshopAssetValidation.ts`.
pub fn is_valid_woff2_container(data: &[u8]) -> bool {
    if data.len() < 48 || &data[0..4] != b"wOF2" {
        return false;
    }
    let declared_len = u32::from_be_bytes([data[8], data[9], data[10], data[11]]) as usize;
    let num_tables = u16::from_be_bytes([data[12], data[13]]);
    declared_len == data.len() && num_tables > 0
}

/// Extracts lowercase `.ext` suffix from a path if present.
pub fn lowercase_extension(path: &str) -> String {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    match file_name.rfind('.') {
        Some(idx) if idx > 0 => file_name[idx..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Returns true if `path` ends with one of `.jpg`, `.jpeg`, `.png`, `.webp`, or `.woff2`.
pub fn is_supported_asset_extension(path: &str) -> bool {
    let ext = lowercase_extension(path);
    THEME_ASSET_EXTENSIONS.contains(&ext.as_str())
}

/// Validates `background://<id>.<ext>` or embedded `data:image/(png|jpeg|webp);base64,...`
/// with binary magic-byte header verification (`src/shared/themeImageSource.ts`).
pub fn is_theme_image_source(value: &str) -> bool {
    if let Ok(parsed) = Url::parse(value) {
        if parsed.scheme().eq_ignore_ascii_case("background")
            && parsed.query().is_none()
            && parsed.fragment().is_none()
        {
            let host = parsed.host_str().unwrap_or("");
            if !host.is_empty() && parsed.path().is_empty() {
                let lower = host.to_ascii_lowercase();
                if let Some((stem, ext)) = lower.rsplit_once('.') {
                    if matches!(ext, "png" | "webp" | "jpg" | "jpeg")
                        && !stem.is_empty()
                        && host.bytes().all(|b| {
                            b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.'
                        })
                    {
                        return !stem.contains('.');
                    }
                }
            }
        }
    }
    if value.len() > 28 * 1024 * 1024 {
        return false;
    }
    let Some((ext, b64)) = parse_image_data_url(value) else {
        return false;
    };
    if b64.len() < 32 {
        return false;
    }
    let prefix_len = b64.len().min(32);
    let aligned_len = prefix_len - (prefix_len % 4);
    if aligned_len < 16 {
        return false;
    }
    let Ok(header) = BASE64_STANDARD.decode(&b64[..aligned_len]) else {
        return false;
    };
    is_valid_asset_magic_bytes(&header, ext)
}

/// Parses `data:image/(png|jpeg|webp);base64,<payload>` returning `(".png"|".jpeg"|".webp", payload)`.
pub fn parse_image_data_url(value: &str) -> Option<(&'static str, &str)> {
    let rest = value.strip_prefix("data:image/")?;
    let (ext, b64) = if let Some(b64) = rest.strip_prefix("png;base64,") {
        (".png", b64)
    } else if let Some(b64) = rest.strip_prefix("jpeg;base64,") {
        (".jpeg", b64)
    } else if let Some(b64) = rest.strip_prefix("webp;base64,") {
        (".webp", b64)
    } else {
        return None;
    };
    if is_valid_base64_chars(b64) {
        Some((ext, b64))
    } else {
        None
    }
}

/// Parses `data:font/woff2;base64,<payload>`.
pub fn parse_font_data_url(value: &str) -> Option<&str> {
    let b64 = value.strip_prefix("data:font/woff2;base64,")?;
    if is_valid_base64_chars(b64) {
        Some(b64)
    } else {
        None
    }
}

/// Checks allowed `theme.id` pattern `/^[a-zA-Z0-9][a-zA-Z0-9._:-]{0,127}$/`.
pub fn is_valid_theme_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 128
        && bytes[0].is_ascii_alphanumeric()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// Checks allowed `asset.id` pattern `/^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$/`.
pub fn is_valid_asset_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 128
        && bytes[0].is_ascii_alphanumeric()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Percent-encodes a single URL path segment in a clean UTF-8 safe manner matching `encodeURIComponent`.
pub fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if keep {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

fn is_valid_base64_chars(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}
