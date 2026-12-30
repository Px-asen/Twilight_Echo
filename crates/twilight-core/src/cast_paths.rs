//! Desktop Cast uses the same local audio boundaries as Electron localPaths.ts:
//! canonical library roots, the five verified managed cache children, or a completed download.
use super::*;
use std::path::{Path, PathBuf};
const MANAGED: [&str; 5] = [
    "renderer-cache",
    "audio-engine-cache",
    "ncm-cache",
    "network-cache",
    "cover-cache",
];
/// Electron creates these direct children on launch and when the user selects a cache.
/// Do not replace a file or follow an out-of-root junction to repair a partial layout.
pub(in crate::hub) fn initialize_cache_layout(root: &Path) {
    let Ok(base) = std::fs::canonicalize(root) else {
        return;
    };
    if !base.is_dir() {
        return;
    }
    let mut missing = Vec::new();
    for name in MANAGED {
        let path = base.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(_)
                if path
                    .canonicalize()
                    .is_ok_and(|p| p.is_dir() && p.starts_with(&base)) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing.push(path),
            _ => return,
        }
    }
    for dir in missing {
        let _ = std::fs::create_dir(dir);
    }
}
fn denied(locale: crate::i18n::AppLocale) -> CoreError {
    CoreError::invalid_arg(crate::i18n::pick(
        locale,
        "音频路径不在已授权目录内，或格式不受支持",
        "Audio path is not in an authorized directory or has an unsupported format",
    ))
}
fn managed(root: &Path, path: &Path) -> bool {
    let Ok(base) = std::fs::canonicalize(root) else {
        return false;
    };
    if !base.is_dir() {
        return false;
    }
    let mut found = false;
    for sub in MANAGED {
        let Ok(dir) = std::fs::canonicalize(base.join(sub)) else {
            return false;
        };
        if !dir.is_dir() || !dir.starts_with(&base) {
            return false;
        }
        found |= path.starts_with(dir)
    }
    found
}
pub(in crate::hub) fn authorize(
    rt: &super::super::TwilightRuntime,
    raw: &str,
) -> CoreResult<PathBuf> {
    let locale = rt.app().resolved_locale();
    let path = std::fs::canonicalize(raw)
        .map_err(|_| CoreError::NotFound(crate::i18n::pick(locale, "找不到要投送的音频文件", "Audio file to cast not found").into()))?;
    if !path.is_file() || !rt.app().scanner().is_supported_audio_path(&path) {
        return Err(denied(locale));
    }
    let store = rt.app().settings();
    let s = store.snapshot();
    let declared = s
        .library_folders
        .iter()
        .filter(|r| !r.trim().is_empty())
        .filter_map(|r| std::fs::canonicalize(r).ok())
        .any(|r| r.is_dir() && path.starts_with(r));
    if declared || rt.downloads().grants_completed_path(&path) {
        return Ok(path);
    }
    if !s.music_cache_path.trim().is_empty() && managed(Path::new(&s.music_cache_path), &path)
        || managed(store.default_cache_for_backup(), &path)
    {
        return Ok(path);
    }
    Err(denied(locale))
}
