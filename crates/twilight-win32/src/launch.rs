use std::{collections::HashSet, path::{Path, PathBuf}};
use crate::error::{Win32Error, Win32Result};
use serde::{Serialize,Deserialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssociatedFileKind {
    Plugin,
    Theme,
    Cue,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssociatedFileEntry {
    pub path: PathBuf,
    pub kind: AssociatedFileKind,
}

const SUPPORTED_AUDIO_EXTENSIONS: &[&str] = &[
    ".mp3", ".flac", ".wav", ".ogg", ".opus", ".aac", ".m4a", ".alac", ".ape", ".wv", ".dsf",
    ".dff", ".wma", ".aiff", ".aif", ".mpc", ".tta",
];

pub fn classify_associated_extension(path: &Path) -> Option<AssociatedFileKind> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| format!(".{}", s.to_ascii_lowercase()))?;
    if ext == ".tep" {
        Some(AssociatedFileKind::Plugin)
    } else if ext == ".tetheme" {
        Some(AssociatedFileKind::Theme)
    } else if ext == ".cue" {
        Some(AssociatedFileKind::Cue)
    } else if SUPPORTED_AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        Some(AssociatedFileKind::Audio)
    } else {
        None
    }
}

#[cfg(windows)]
fn normalize_path_lexical(path: &Path) -> PathBuf {
    use std::path::Component;

    let raw = path.to_string_lossy().replace('/', "\\");
    let mut out = PathBuf::new();
    let mut has_root = false;
    let mut normal_depth = 0usize;
    for comp in Path::new(&raw).components() {
        match comp {
            Component::Prefix(prefix) => {
                out.push(prefix.as_os_str());
            }
            Component::RootDir => {
                has_root = true;
                out.push(Component::RootDir.as_os_str());
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if normal_depth > 0 {
                    out.pop();
                    normal_depth -= 1;
                } else if !has_root {
                    out.push(Component::ParentDir.as_os_str());
                }
            }
            Component::Normal(part) => {
                out.push(part);
                normal_depth += 1;
            }
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

#[cfg(windows)]
fn associated_path_dedup_key(resolved: &Path) -> String {
    if let Ok(canon) = std::fs::canonicalize(resolved) {
        let s = canon.to_string_lossy();
        if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}").to_ascii_lowercase();
        }
        if let Some(local) = s.strip_prefix(r"\\?\") {
            return local.to_ascii_lowercase();
        }
        return s.to_ascii_lowercase();
    }
    let s = resolved.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}").to_ascii_lowercase()
    } else if let Some(local) = s.strip_prefix(r"\\?\") {
        local.to_ascii_lowercase()
    } else {
        s.to_ascii_lowercase()
    }
}

#[cfg(unix)]
fn normalize_path_lexical(path: &Path) -> PathBuf { path.to_path_buf() }
#[cfg(unix)]
fn associated_path_dedup_key(path: &Path) -> PathBuf { path.canonicalize().unwrap_or_else(|_|path.to_path_buf()) }
/// Extracts deduplicated valid local associated file paths (`.tep`, `.tetheme`, `.cue`, audio files)
/// from process `argv` (ignoring `argv[0]`, CLI flags, and URLs).
pub fn extract_associated_file_paths<F>(
    argv: &[String],
    cwd: &Path,
    file_exists: F,
) -> Vec<AssociatedFileEntry>
where
    F: Fn(&Path) -> bool,
{
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in argv.iter().skip(1) {
        let mut trimmed = raw.trim();
        if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
            trimmed = trimmed[1..trimmed.len() - 1].trim();
        }
        if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains('\0') {
            continue;
        }
        if let Some(idx) = trimmed.find("://")
            && idx > 0
            && trimmed[..idx]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        {
            continue;
        }
        let candidate = Path::new(trimmed);
        let Some(kind) = classify_associated_extension(candidate) else {
            continue;
        };
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            cwd.join(candidate)
        };
        let resolved = normalize_path_lexical(&joined);
        if !file_exists(&resolved) {
            continue;
        }
        let key = associated_path_dedup_key(&resolved);
        if !seen.insert(key) {
            continue;
        }
        out.push(AssociatedFileEntry {
            path: resolved,
            kind,
        });
    }
    out
}

pub(crate) const SINGLE_INSTANCE_MAX_PAYLOAD_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SingleInstanceMessage {
    pub cwd: String,
    pub argv: Vec<String>,
}

pub(crate) fn fnv1a_hex(input: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in input.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Validates an external `http://` or `https://` URL before opening it with the OS shell.
pub fn validate_external_http_url(url: &str) -> Win32Result<&str> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.len() >= 4096 {
        return Err(Win32Error::InvalidArgument("invalid external URL length".into()));
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(Win32Error::InvalidArgument(
            "only http:// and https:// URLs can be opened externally".into(),
        ));
    }
    Ok(trimmed)
}
