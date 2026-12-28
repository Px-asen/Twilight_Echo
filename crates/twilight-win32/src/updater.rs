//! GitHub Releases application self-updater (`Px-asen/Twilight_Echo`).
//!
//! Faithfully mirrors `appUpdateHelpers.ts`, `appUpdateRelease.ts`, `appUpdateDownload.ts`,
//! `appUpdateRepository.ts`, and `appUpdateManager.ts`:
//! - `ETag` / `If-None-Match` 304 release cache (`4 MiB` response guard)
//! - `stable` vs `preview` SemVer parser & numeric-length comparator
//! - Architecture-filtered Windows installer selector (`*setup.exe` > `*.exe`)
//! - Mandatory SHA-256 verification (asset `digest`, release body, `*.sha256[.txt]`, `sha256sums`)
//! - `.part` `Range` resumable download, strict `206 Content-Range` check, `30s` stall timer,
//!   3 retries, `250ms` progress throttling, and dual SHA-256 verification before install launch
//! - Atomic `state.json` persistence (`.tmp` + `.bak`) and stale update file cleanup

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::{Mutex as AsyncMutex, Notify};

use crate::locale::active_locale;

pub const GITHUB_OWNER: &str = "Px-asen";
pub const GITHUB_REPO: &str = "Twilight_Echo";
pub const GITHUB_URL: &str = "https://github.com/Px-asen/Twilight_Echo";
pub const RELEASES_URL: &str = "https://github.com/Px-asen/Twilight_Echo/releases";
pub const GITHUB_API_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/Px-asen/Twilight_Echo/releases/latest";
pub const GITHUB_API_RELEASES_URL: &str =
    "https://api.github.com/repos/Px-asen/Twilight_Echo/releases?per_page=100";

pub const DEFAULT_CHECK_INTERVAL_HOURS: u32 = 24;
pub const AUTO_CHECK_THROTTLE_MS: i64 = 30 * 60_000;
pub const DEFAULT_DOWNLOAD_STALL_TIMEOUT_MS: u64 = 30_000;
pub const MAX_RELEASE_JSON_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_ASSET_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppUpdateChannel {
    #[default]
    Stable,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppUpdateErrorCode {
    Network,
    Timeout,
    RateLimit,
    Http,
    Disk,
    Checksum,
    InvalidRelease,
    NoAsset,
    NoChecksum,
    UnsupportedPlatform,
    Busy,
    Persistence,
    Install,
}

#[derive(Debug, Error, Clone)]
#[error("{message}")]
pub struct UpdateError {
    pub code: AppUpdateErrorCode,
    pub message: String,
    pub retryable: bool,
}

impl UpdateError {
    pub fn new(code: AppUpdateErrorCode, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            code,
            message: message.into(),
            retryable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdatePreferences {
    pub auto_check: bool,
    pub channel: AppUpdateChannel,
    pub check_interval_hours: u32,
    pub skipped_version: String,
    pub remind_after: i64,
}

impl Default for AppUpdatePreferences {
    fn default() -> Self {
        Self {
            auto_check: true,
            channel: AppUpdateChannel::Stable,
            check_interval_hours: DEFAULT_CHECK_INTERVAL_HOURS,
            skipped_version: String::new(),
            remind_after: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateCheckResult {
    pub has_update: bool,
    pub current_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_checksum: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<AppUpdateErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppUpdateProgressPhase {
    #[default]
    Idle,
    Resolving,
    Downloading,
    Retrying,
    Cancelling,
    Cancelled,
    Paused,
    Verifying,
    Ready,
    Installing,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateProgress {
    pub phase: AppUpdateProgressPhase,
    pub percent: u8,
    pub received_bytes: u64,
    pub total_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installer_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_per_second: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<AppUpdateErrorCode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAsset {
    pub version: String,
    pub name: String,
    pub size: u64,
    pub url: String,
    pub sha256: String,
}

impl UpdateAsset {
    pub fn is_valid(&self) -> bool {
        parse_app_version(&self.version).is_some()
            && is_safe_asset_name(&self.name)
            && self.size > 0
            && self.size <= MAX_ASSET_BYTES
            && self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && self.url.to_ascii_lowercase().starts_with("https://")
            && self.url.len() < 4096
    }

    #[cfg(test)]
    pub fn is_valid_allow_http_for_test(&self) -> bool {
        parse_app_version(&self.version).is_some()
            && is_safe_asset_name(&self.name)
            && self.size > 0
            && self.size <= MAX_ASSET_BYTES
            && self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && (self.url.to_ascii_lowercase().starts_with("https://")
                || self
                    .url
                    .to_ascii_lowercase()
                    .starts_with("http://127.0.0.1:")
                || self
                    .url
                    .to_ascii_lowercase()
                    .starts_with("http://localhost:"))
            && self.url.len() < 4096
    }
}

fn is_safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() < 200
        && name.to_ascii_lowercase().ends_with(".exe")
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'(' | b')' | b' ' | b'-')
        })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateNotice {
    pub id: String,
    pub kind: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_update_instructions: Option<String>,
    pub revision: u64,
    pub checking: bool,
    pub checked_at: i64,
    pub check: Option<AppUpdateCheckResult>,
    pub progress: AppUpdateProgress,
    pub preferences: AppUpdatePreferences,
    pub ready_version: Option<String>,
    pub pending_install_version: Option<String>,
    pub completed_version: Option<String>,
    pub notice: Option<UpdateNotice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubAssetLike {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub browser_download_url: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubReleaseLike {
    #[serde(default)]
    pub tag_name: Option<String>,
    #[serde(default)]
    pub draft: Option<bool>,
    #[serde(default)]
    pub prerelease: Option<bool>,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub assets: Vec<GithubAssetLike>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAppVersion {
    pub version: String,
    pub core: [String; 3],
    pub pre: Vec<String>,
}

pub fn parse_app_version(input: &str) -> Option<ParsedAppVersion> {
    if input.len() > 128 {
        return None;
    }
    let trimmed = input.trim();
    let version = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let no_build = version.split('+').next()?;
    let (core_str, pre_str) = match no_build.split_once('-') {
        Some((c, p)) => {
            if p.is_empty() {
                return None;
            }
            (c, Some(p))
        }
        None => (no_build, None),
    };
    let mut parts = core_str.split('.');
    let p0 = parts.next()?;
    let p1 = parts.next()?;
    let p2 = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let valid_core_num = |s: &str| {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
    };
    if !valid_core_num(p0) || !valid_core_num(p1) || !valid_core_num(p2) {
        return None;
    }
    let pre = if let Some(p) = pre_str {
        let mut list = Vec::new();
        for seg in p.split('.') {
            if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return None;
            }
            if seg.len() > 1 && seg.starts_with('0') && seg.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            list.push(seg.to_string());
        }
        list
    } else {
        Vec::new()
    };

    Some(ParsedAppVersion {
        version: version.to_string(),
        core: [p0.to_string(), p1.to_string(), p2.to_string()],
        pre,
    })
}

fn compare_numeric_strings(x: &str, y: &str) -> std::cmp::Ordering {
    x.len().cmp(&y.len()).then_with(|| x.cmp(y))
}

pub fn compare_app_versions(a: &str, b: &str) -> Result<i32, UpdateError> {
    let left = parse_app_version(a).ok_or_else(|| {
        UpdateError::new(
            AppUpdateErrorCode::InvalidRelease,
            "Invalid application version",
            false,
        )
    })?;
    let right = parse_app_version(b).ok_or_else(|| {
        UpdateError::new(
            AppUpdateErrorCode::InvalidRelease,
            "Invalid application version",
            false,
        )
    })?;
    for i in 0..3 {
        match compare_numeric_strings(&left.core[i], &right.core[i]) {
            std::cmp::Ordering::Less => return Ok(-1),
            std::cmp::Ordering::Greater => return Ok(1),
            std::cmp::Ordering::Equal => {}
        }
    }
    if left.pre.is_empty() || right.pre.is_empty() {
        let ord = i32::from(left.pre.is_empty()) - i32::from(right.pre.is_empty());
        return Ok(ord);
    }
    for i in 0..left.pre.len().max(right.pre.len()) {
        match (left.pre.get(i), right.pre.get(i)) {
            (None, Some(_)) => return Ok(-1),
            (Some(_), None) => return Ok(1),
            (None, None) => break,
            (Some(x), Some(y)) => {
                if x == y {
                    continue;
                }
                let xn = x.bytes().all(|b| b.is_ascii_digit());
                let yn = y.bytes().all(|b| b.is_ascii_digit());
                let ord = match (xn, yn) {
                    (true, true) => compare_numeric_strings(x, y),
                    (true, false) => std::cmp::Ordering::Less,
                    (false, true) => std::cmp::Ordering::Greater,
                    (false, false) => x.cmp(y),
                };
                if ord != std::cmp::Ordering::Equal {
                    return Ok(if ord == std::cmp::Ordering::Greater {
                        1
                    } else {
                        -1
                    });
                }
            }
        }
    }
    Ok(0)
}

pub fn pick_windows_asset<'a>(
    assets: &'a [GithubAssetLike],
    arch: &str,
) -> Option<&'a GithubAssetLike> {
    pick_windows_asset_for(assets, arch, false)
}

fn gpui_setup_name(name: &str, arch: &str) -> bool {
    let name=name.to_ascii_lowercase();
    name.starts_with("twilightecho-gpui-") && name.ends_with("-setup.exe")
        && name.split(['-', '_', '.']).any(|token| token == arch)
}

fn pick_windows_asset_for<'a>(assets: &'a [GithubAssetLike], arch: &str, gpui_only: bool) -> Option<&'a GithubAssetLike> {
    let other_arches: Vec<&str> = ["arm64", "x64", "ia32"]
        .into_iter()
        .filter(|&a| a != arch)
        .collect();
    let named: Vec<&GithubAssetLike> = assets
        .iter()
        .filter(|asset| {
            let Some(name) = asset.name.as_deref() else {
                return false;
            };
            if asset.browser_download_url.is_none() || name.contains('\\') || name.contains('/') {
                return false;
            }
            if gpui_only && !gpui_setup_name(name, arch) { return false; }
            let lower = name.to_ascii_lowercase();
            !other_arches
                .iter()
                .any(|other| lower.split(['-', '_', '.']).any(|tok| tok == *other))
        })
        .collect();

    if let Some(setup) = named.iter().find(|a| {
        a.name
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase()
            .ends_with("setup.exe")
    }) {
        return Some(*setup);
    }
    named.into_iter().find(|a| {
        a.name
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase()
            .ends_with(".exe")
    })
}

pub fn pick_latest_available_release(
    releases: &[GithubReleaseLike],
    channel: AppUpdateChannel,
) -> Option<&GithubReleaseLike> {
    releases
        .iter()
        .filter(|release| {
            if release.draft == Some(true) {
                return false;
            }
            let Some(ver) = release.tag_name.as_deref().and_then(parse_app_version) else {
                return false;
            };
            channel == AppUpdateChannel::Preview
                || (release.prerelease != Some(true) && ver.pre.is_empty())
        })
        .max_by(|a, b| {
            let ord = compare_app_versions(
                a.tag_name.as_deref().unwrap_or("0.0.0"),
                b.tag_name.as_deref().unwrap_or("0.0.0"),
            )
            .unwrap_or(0);
            ord.cmp(&0)
        })
}

pub fn extract_asset_digest_sha256(digest: Option<&str>) -> Option<String> {
    let raw = digest?.trim();
    let hex_part = raw
        .strip_prefix("sha256:")
        .or_else(|| raw.strip_prefix("SHA256:"))?;
    if hex_part.len() == 64 && hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex_part.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn extract_checksum_from_body(body: &str, asset_name: &str) -> Option<String> {
    if body.is_empty() || asset_name.is_empty() {
        return None;
    }
    let needle = asset_name.to_ascii_lowercase();
    for line in body.lines() {
        let lower = line.to_ascii_lowercase();
        if !contains_bounded_token(&lower, &needle) {
            continue;
        }
        if let Some(hex64) = find_sha256_hex(&lower) {
            return Some(hex64);
        }
    }
    None
}

fn contains_bounded_token(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let left_ok = abs == 0
            || matches!(
                haystack.as_bytes()[abs - 1],
                b' ' | b'\t' | b'*' | b'`' | b'('
            );
        let right = abs + needle.len();
        let right_ok = right == haystack.len()
            || matches!(
                haystack.as_bytes()[right],
                b' ' | b'\t' | b'`' | b')' | b'\r' | b'\n'
            );
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn find_sha256_hex(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 64 <= bytes.len() {
        if bytes[i..i + 64].iter().all(|b| b.is_ascii_hexdigit()) {
            let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let right_ok = i + 64 == bytes.len() || !bytes[i + 64].is_ascii_alphanumeric();
            if left_ok && right_ok {
                return Some(text[i..i + 64].to_ascii_lowercase());
            }
        }
        i += 1;
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateRecord {
    pub preferences: AppUpdatePreferences,
    pub checked_at: i64,
    pub check: Option<AppUpdateCheckResult>,
    pub asset: Option<UpdateAsset>,
    pub ready: Option<UpdateAsset>,
    pub pending_install: Option<String>,
}

/// Manages `state.json` atomic persistence (`.tmp` + `.bak`) and downloaded `.exe` / `.part` artifacts.
#[derive(Debug, Clone)]
pub struct AppUpdateRepository {
    pub directory: PathBuf,
}

impl AppUpdateRepository {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    pub fn state_path(&self) -> PathBuf {
        self.directory.join("state.json")
    }

    pub fn installer(&self, asset: &UpdateAsset) -> PathBuf {
        self.directory
            .join(format!("{}-{}", asset.sha256, asset.name))
    }

    pub fn partial(&self, asset: &UpdateAsset) -> PathBuf {
        self.directory
            .join(format!("{}-{}.part", asset.sha256, asset.name))
    }

    pub fn read(&self) -> UpdateRecord {
        let primary = self.state_path();
        let backup = self.directory.join("state.json.bak");
        for path in [&primary, &backup] {
            if let Ok(bytes) = fs::read(path)
                && bytes.len() <= 512 * 1024
                && let Ok(mut rec) = serde_json::from_slice::<UpdateRecord>(&bytes)
            {
                if ![6u32, 24, 72].contains(&rec.preferences.check_interval_hours) {
                    rec.preferences.check_interval_hours = 24;
                }
                if rec.asset.as_ref().is_some_and(|a| !a.is_valid()) {
                    rec.asset = None;
                }
                if rec.ready.as_ref().is_some_and(|a| !a.is_valid()) {
                    rec.ready = None;
                }
                return rec;
            }
        }
        UpdateRecord::default()
    }

    pub fn write(&self, record: &UpdateRecord) -> Result<(), UpdateError> {
        let locale = active_locale();
        fs::create_dir_all(&self.directory).map_err(|e| {
            UpdateError::new(
                AppUpdateErrorCode::Persistence,
                if locale.is_en() {
                    format!("Failed to create updates directory: {e}")
                } else {
                    format!("无法创建更新目录: {e}")
                },
                false,
            )
        })?;
        let json = serde_json::to_vec_pretty(record).map_err(|e| {
            UpdateError::new(
                AppUpdateErrorCode::Persistence,
                if locale.is_en() {
                    format!("Failed to serialize update state: {e}")
                } else {
                    format!("无法序列化更新状态: {e}")
                },
                false,
            )
        })?;
        if json.len() > 512 * 1024 {
            return Err(UpdateError::new(
                AppUpdateErrorCode::Persistence,
                locale.l(
                    "更新状态文件超过 512 KiB 限制",
                    "Update state file exceeds 512 KiB limit",
                ),
                false,
            ));
        }
        let target = self.state_path();
        let tmp = self.directory.join("state.json.tmp");
        let bak = self.directory.join("state.json.bak");
        {
            let mut f = File::create(&tmp).map_err(|e| {
                UpdateError::new(AppUpdateErrorCode::Persistence, e.to_string(), false)
            })?;
            f.write_all(&json).map_err(|e| {
                UpdateError::new(AppUpdateErrorCode::Persistence, e.to_string(), false)
            })?;
            f.sync_all().map_err(|e| {
                UpdateError::new(AppUpdateErrorCode::Persistence, e.to_string(), false)
            })?;
        }
        if target.exists() {
            let _ = fs::copy(&target, &bak);
        }
        fs::rename(&tmp, &target)
            .map_err(|e| UpdateError::new(AppUpdateErrorCode::Persistence, e.to_string(), false))?;
        Ok(())
    }

    pub fn size(&self, path: &Path) -> u64 {
        fs::metadata(path)
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len())
            .unwrap_or(0)
    }

    pub fn remove_asset_files(&self, asset: &UpdateAsset) {
        let _ = fs::remove_file(self.installer(asset));
        let _ = fs::remove_file(self.partial(asset));
    }

    /// Removes stale `<64hex>-*.exe[.part]` updater files not present in `keep`.
    pub fn cleanup(&self, keep: &[&UpdateAsset]) {
        let Ok(entries) = fs::read_dir(&self.directory) else {
            return;
        };
        let retained: Vec<PathBuf> = keep
            .iter()
            .flat_map(|a| [self.installer(a), self.partial(a)])
            .collect();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            let lower = name_str.to_ascii_lowercase();
            let matches_updater_pattern = lower.len() > 69
                && lower.as_bytes().get(64) == Some(&b'-')
                && lower[..64]
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                && (lower.ends_with(".exe") || lower.ends_with(".exe.part"));
            if matches_updater_pattern && !retained.iter().any(|r| r == &entry.path()) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

pub fn hash_update_file(path: &Path) -> Result<String, UpdateError> {
    let locale = active_locale();
    let mut f = File::open(path).map_err(|e| {
        UpdateError::new(
            AppUpdateErrorCode::Disk,
            if locale.is_en() {
                format!("Failed to read update file: {e}")
            } else {
                format!("无法读取更新文件: {e}")
            },
            false,
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| {
            UpdateError::new(
                AppUpdateErrorCode::Disk,
                if locale.is_en() {
                    format!("Checksum read failed: {e}")
                } else {
                    format!("校验读取失败: {e}")
                },
                false,
            )
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

struct CachedEtag {
    etag: String,
    body: String,
}

/// The desktop renderer changed, not the user's update schedule. Transfer the three
/// preferences without adopting a ready Electron installer or changing its repository.
pub fn initialize_gpui_update_preferences(profile: &Path, target: &Path) -> Result<(),UpdateError> {
    let repo=AppUpdateRepository::new(target);
    let old=AppUpdateRepository::new(profile.join("updates"));
    if !repo.state_path().exists() && !target.join("state.json.bak").exists()
        && (old.state_path().exists() || old.directory.join("state.json.bak").exists()) {
        let prefs=old.read().preferences;
        repo.write(&UpdateRecord {preferences:AppUpdatePreferences{auto_check:prefs.auto_check,channel:prefs.channel,check_interval_hours:prefs.check_interval_hours,..Default::default()},..Default::default()})?;
    }
    Ok(())
}

pub struct AppUpdateReleaseClient {
    gpui_only: bool,
    http: reqwest::Client,
    latest_url: String,
    releases_url: String,
    allow_http_for_test: bool,
    etag_cache: Mutex<HashMap<String, CachedEtag>>,
}

impl AppUpdateReleaseClient {
    pub fn new(
        latest_url: impl Into<String>,
        releases_url: impl Into<String>,
    ) -> Result<Self, UpdateError> {
        Self::with_http_policy(latest_url, releases_url, false)
    }

    #[cfg(test)]
    pub(crate) fn new_allow_http_for_test(
        latest_url: impl Into<String>,
        releases_url: impl Into<String>,
    ) -> Result<Self, UpdateError> {
        Self::with_http_policy(latest_url, releases_url, true)
    }

    fn with_http_policy(
        latest_url: impl Into<String>,
        releases_url: impl Into<String>,
        allow_http_for_test: bool,
    ) -> Result<Self, UpdateError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent("TwilightEcho-Updater")
            .build()
            .map_err(|e| UpdateError::new(AppUpdateErrorCode::Network, e.to_string(), true))?;
        Ok(Self {
            gpui_only: false,
            http,
            latest_url: latest_url.into(),
            releases_url: releases_url.into(),
            allow_http_for_test,
            etag_cache: Mutex::new(HashMap::new()),
        })
    }

    /// The native desktop shares a release feed with Electron, not its install target.
    pub fn for_gpui_desktop(mut self) -> Self { self.gpui_only=true; self }
    pub fn github_default() -> Result<Self, UpdateError> {
        Self::new(GITHUB_API_LATEST_RELEASE_URL, GITHUB_API_RELEASES_URL)
    }

    async fn fetch_text(&self, url: &str, use_etag: bool) -> Result<Option<String>, UpdateError> {
        let cached_etag = if use_etag {
            self.etag_cache.lock().get(url).map(|c| c.etag.clone())
        } else {
            None
        };
        let mut req = self
            .http
            .get(url)
            .header("Accept", "application/vnd.github+json");
        if let Some(ref etag) = cached_etag {
            req = req.header("If-None-Match", etag);
        }
        let locale = active_locale();
        let mut resp = req.send().await.map_err(|e| {
            if e.is_timeout() {
                UpdateError::new(
                    AppUpdateErrorCode::Timeout,
                    locale.l(
                        "连接超时或下载长时间没有进度，请重试",
                        "Connection timed out or download stalled; please retry",
                    ),
                    true,
                )
            } else {
                UpdateError::new(
                    AppUpdateErrorCode::Network,
                    if locale.is_en() {
                        format!("Network connection failed: {e}")
                    } else {
                        format!("网络连接失败: {e}")
                    },
                    true,
                )
            }
        })?;
        let status = resp.status();
        if status.as_u16() == 304
            && let Some(cached) = self.etag_cache.lock().get(url)
        {
            return Ok(Some(cached.body.clone()));
        }
        if status.as_u16() == 404 && url == self.latest_url {
            return Ok(None);
        }
        if status.as_u16() == 429
            || (status.as_u16() == 403
                && resp
                    .headers()
                    .get("x-ratelimit-remaining")
                    .and_then(|v| v.to_str().ok())
                    == Some("0"))
        {
            return Err(UpdateError::new(
                AppUpdateErrorCode::RateLimit,
                locale.l(
                    "更新服务请求过于频繁，请稍后重试",
                    "Too many update requests; please try again later",
                ),
                false,
            ));
        }
        if !status.is_success() {
            return Err(UpdateError::new(
                AppUpdateErrorCode::Http,
                if locale.is_en() {
                    format!("Update service returned HTTP {}", status.as_u16())
                } else {
                    format!("更新服务返回 HTTP {}", status.as_u16())
                },
                status.is_server_error() || status.as_u16() == 408,
            ));
        }

        let etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        let mut buf = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| UpdateError::new(AppUpdateErrorCode::Network, e.to_string(), true))?
        {
            if buf.len() + chunk.len() > MAX_RELEASE_JSON_BYTES {
                return Err(UpdateError::new(
                    AppUpdateErrorCode::InvalidRelease,
                    locale.l("更新信息超出大小限制", "Update metadata exceeds size limit"),
                    false,
                ));
            }
            buf.extend_from_slice(&chunk);
        }
        let text = String::from_utf8(buf).map_err(|_| {
            UpdateError::new(
                AppUpdateErrorCode::InvalidRelease,
                locale.l(
                    "更新服务返回无效 UTF-8",
                    "Update service returned invalid UTF-8",
                ),
                false,
            )
        })?;
        if use_etag && let Some(etag) = etag {
            self.etag_cache.lock().insert(
                url.to_string(),
                CachedEtag {
                    etag,
                    body: text.clone(),
                },
            );
        }
        Ok(Some(text))
    }

    pub async fn resolve(
        &self,
        current_version: &str,
        channel: AppUpdateChannel,
        platform: &str,
        arch: &str,
    ) -> Result<(AppUpdateCheckResult, Option<UpdateAsset>), UpdateError> {
        let locale = active_locale();
        let mut release: Option<GithubReleaseLike> = None;
        if channel == AppUpdateChannel::Stable
            && let Some(text) = self.fetch_text(&self.latest_url, true).await?
        {
            let parsed: GithubReleaseLike = serde_json::from_str(&text).map_err(|_| {
                UpdateError::new(
                    AppUpdateErrorCode::InvalidRelease,
                    locale.l("更新服务返回无效信息", "Update service returned invalid metadata"),
                    false,
                )
            })?;
            if !self.gpui_only || pick_windows_asset_for(&parsed.assets, arch, true).is_some() {
                release = Some(parsed);
            }
        }
        if release.is_none() || channel == AppUpdateChannel::Preview {
            let text = self
                .fetch_text(&self.releases_url, true)
                .await?
                .ok_or_else(|| {
                    UpdateError::new(
                        AppUpdateErrorCode::InvalidRelease,
                        locale.l("版本列表为空", "Release list is empty"),
                        false,
                    )
                })?;
            let mut list: Vec<GithubReleaseLike> = serde_json::from_str(&text).map_err(|_| {
                UpdateError::new(
                    AppUpdateErrorCode::InvalidRelease,
                    locale.l("版本列表格式无效", "Invalid release list format"),
                    false,
                )
            })?;
            if self.gpui_only {
                list.retain(|r| pick_windows_asset_for(&r.assets, arch, true).is_some());
            }
            release = pick_latest_available_release(&list, channel).cloned();
        }
        let Some(release) = release else {
            return Ok((
                AppUpdateCheckResult {
                    has_update: false,
                    current_version: current_version.to_string(),
                    release_url: Some(RELEASES_URL.to_string()),
                    error: self.gpui_only.then_some(AppUpdateErrorCode::NoAsset),
                    message: self.gpui_only.then(|| {
                        locale
                            .l(
                                "当前频道尚未发布适用于此架构的 GPUI 安装程序。",
                                "No GPUI installer for this architecture has been published on this channel yet.",
                            )
                            .into()
                    }),
                    ..Default::default()
                },
                None,
            ));
        };
        self.resolve_release(release, current_version, channel, platform, arch)
            .await
    }

    async fn resolve_release(
        &self,
        release: GithubReleaseLike,
        current_version: &str,
        channel: AppUpdateChannel,
        platform: &str,
        arch: &str,
    ) -> Result<(AppUpdateCheckResult, Option<UpdateAsset>), UpdateError> {
        let locale = active_locale();
        let tag = release.tag_name.as_deref().unwrap_or("");
        let version = parse_app_version(tag).ok_or_else(|| {
            UpdateError::new(
                AppUpdateErrorCode::InvalidRelease,
                locale.l(
                    "发布版本与所选更新频道不匹配",
                    "Release does not match the selected update channel",
                ),
                false,
            )
        })?;
        if pick_latest_available_release(std::slice::from_ref(&release), channel).is_none() {
            return Err(UpdateError::new(
                AppUpdateErrorCode::InvalidRelease,
                locale.l(
                    "发布版本与所选更新频道不匹配",
                    "Release does not match the selected update channel",
                ),
                false,
            ));
        }

        let has_update = compare_app_versions(&version.version, current_version)? > 0;
        let release_url = release
            .html_url
            .as_deref()
            .filter(|u| u.starts_with("https://github.com/"))
            .unwrap_or(RELEASES_URL)
            .to_string();
        let notes = release
            .body
            .as_deref()
            .map(|b| b.chars().take(100_000).collect::<String>())
            .unwrap_or_default();

        let mut check = AppUpdateCheckResult {
            has_update,
            current_version: current_version.to_string(),
            latest_version: Some(version.version.clone()),
            release_url: Some(release_url),
            release_notes: Some(notes.clone()),
            published_at: release.published_at.clone(),
            ..Default::default()
        };
        if !has_update {
            return Ok((check, None));
        }
        if platform != "win32" && platform != "windows" {
            check.error = Some(AppUpdateErrorCode::UnsupportedPlatform);
            check.message = Some(
                locale
                    .l(
                        "当前平台请从发布页手动下载",
                        "Please download manually from the releases page for this platform",
                    )
                    .into(),
            );
            return Ok((check, None));
        }
        let Some(selected) = pick_windows_asset_for(&release.assets, arch, self.gpui_only) else {
            check.error = Some(AppUpdateErrorCode::NoAsset);
            check.message = Some(
                locale
                    .l(
                        "发布页未提供适合当前平台的 Windows 安装包",
                        "No Windows installer for this platform was found in the release",
                    )
                    .into(),
            );
            return Ok((check, None));
        };
        let asset_name = selected.name.clone().unwrap_or_default();
        let asset_url = selected.browser_download_url.clone().unwrap_or_default();
        let asset_size = selected.size.unwrap_or(0);
        check.asset_name = Some(asset_name.clone());
        check.asset_size = Some(asset_size);

        let mut sha256 = extract_asset_digest_sha256(selected.digest.as_deref())
            .or_else(|| extract_checksum_from_body(&notes, &asset_name));
        if sha256.is_none() {
            let exact_names = [
                format!("{}.sha256", asset_name.to_ascii_lowercase()),
                format!("{}.sha256.txt", asset_name.to_ascii_lowercase()),
            ];
            let exact = release.assets.iter().find(|a| {
                a.name
                    .as_deref()
                    .is_some_and(|n| exact_names.contains(&n.to_ascii_lowercase()))
            });
            let sums = exact.or_else(|| {
                release.assets.iter().find(|a| {
                    matches!(
                        a.name.as_deref().map(str::to_ascii_lowercase).as_deref(),
                        Some("sha256sums" | "sha256sums.txt" | "checksum.txt" | "checksums.txt")
                    )
                })
            });
            if let Some(sums_asset) = sums
                && let Some(sums_url) = sums_asset.browser_download_url.as_deref()
                && (sums_url.starts_with("https://")
                    || (self.allow_http_for_test
                        && (sums_url.starts_with("http://127.0.0.1:")
                            || sums_url.starts_with("http://localhost:"))))
                && let Some(sums_text) = self.fetch_text(sums_url, false).await?
            {
                sha256 = extract_checksum_from_body(&sums_text, &asset_name);
                if sha256.is_none()
                    && exact.is_some()
                    && sums_text.trim().len() == 64
                    && sums_text.trim().bytes().all(|b| b.is_ascii_hexdigit())
                {
                    sha256 = Some(sums_text.trim().to_ascii_lowercase());
                }
            }
        }

        let Some(sha256) = sha256 else {
            check.has_checksum = Some(false);
            check.error = Some(AppUpdateErrorCode::NoChecksum);
            check.message = Some(
                locale
                    .l(
                        "GitHub Release 未提供 Windows 安装包的 SHA-256 校验和，已拒绝下载",
                        "GitHub Release did not provide a SHA-256 checksum for the Windows installer; download rejected",
                    )
                    .into(),
            );
            return Ok((check, None));
        };

        let asset = UpdateAsset {
            version: version.version,
            name: asset_name,
            size: asset_size,
            url: asset_url,
            sha256,
        };
        #[cfg(test)]
        let asset_valid = if self.allow_http_for_test {
            asset.is_valid_allow_http_for_test()
        } else {
            asset.is_valid()
        };
        #[cfg(not(test))]
        let asset_valid = asset.is_valid();
        if !asset_valid {
            return Err(UpdateError::new(
                AppUpdateErrorCode::InvalidRelease,
                locale.l("安装包信息无效", "Invalid installer metadata"),
                false,
            ));
        }
        check.has_checksum = Some(true);
        Ok((check, Some(asset)))
    }
}

#[derive(Debug, Clone)]
pub struct DownloadOptions {
    pub stall_timeout: Duration,
    pub retry_delay_base: Duration,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            stall_timeout: Duration::from_millis(DEFAULT_DOWNLOAD_STALL_TIMEOUT_MS),
            retry_delay_base: Duration::from_secs(1),
        }
    }
}

/// Validates an HTTP `206 Partial Content` `Content-Range: bytes <start>-<end>/<total>` header.
pub fn parse_and_validate_content_range(
    header: &str,
    expected_offset: u64,
    expected_total: u64,
) -> bool {
    let Some(rest) = header.trim().strip_prefix("bytes ") else {
        return false;
    };
    let Some((range_part, total_part)) = rest.split_once('/') else {
        return false;
    };
    let Some((start_s, end_s)) = range_part.split_once('-') else {
        return false;
    };
    let (Ok(start), Ok(end), Ok(total)) = (
        start_s.parse::<u64>(),
        end_s.parse::<u64>(),
        total_part.parse::<u64>(),
    ) else {
        return false;
    };
    start == expected_offset
        && total == expected_total
        && end >= expected_offset
        && end < expected_total
}

fn cancelled_download_error() -> UpdateError {
    UpdateError::new(
        AppUpdateErrorCode::Network,
        active_locale().l("已取消下载", "Download cancelled"),
        false,
    )
}

async fn await_or_cancel<Fut, T>(
    cancelled: &AtomicBool,
    cancel_notify: &Notify,
    fut: Fut,
) -> Result<T, UpdateError>
where
    Fut: std::future::Future<Output = T>,
{
    let notified = cancel_notify.notified();
    tokio::pin!(notified);
    notified.as_mut().enable();
    if cancelled.load(Ordering::Acquire) {
        return Err(cancelled_download_error());
    }
    tokio::select! {
        biased;
        _ = &mut notified => Err(cancelled_download_error()),
        out = fut => Ok(out),
    }
}

/// Downloads `asset` into `<sha256>-<name>.part` with HTTP `Range` resume, 30s stall timeout,
/// 3 retries, `250ms` throttled progress callbacks, and SHA-256 verification before atomic rename.
pub async fn download_verified_update<F>(
    asset: &UpdateAsset,
    repository: &AppUpdateRepository,
    http: &reqwest::Client,
    cancelled: Arc<AtomicBool>,
    on_progress: F,
    options: DownloadOptions,
) -> Result<PathBuf, UpdateError>
where
    F: FnMut(AppUpdateProgress),
{
    download_verified_update_with_notify(
        asset,
        repository,
        http,
        cancelled,
        Arc::new(Notify::new()),
        on_progress,
        options,
    )
    .await
}

/// Same as [`download_verified_update`], plus immediate cancellation wake-up via `cancel_notify`.
pub async fn download_verified_update_with_notify<F>(
    asset: &UpdateAsset,
    repository: &AppUpdateRepository,
    http: &reqwest::Client,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
    mut on_progress: F,
    options: DownloadOptions,
) -> Result<PathBuf, UpdateError>
where
    F: FnMut(AppUpdateProgress),
{
    let target = repository.installer(asset);
    let partial = repository.partial(asset);
    fs::create_dir_all(&repository.directory)
        .map_err(|e| UpdateError::new(AppUpdateErrorCode::Disk, e.to_string(), false))?;

    if repository.size(&target) == asset.size {
        on_progress(AppUpdateProgress {
            phase: AppUpdateProgressPhase::Verifying,
            percent: 100,
            received_bytes: asset.size,
            total_bytes: asset.size,
            version: Some(asset.version.clone()),
            asset_name: Some(asset.name.clone()),
            message: Some(
                active_locale()
                    .l("正在校验安装包…", "Verifying installer…")
                    .into(),
            ),
            ..Default::default()
        });
        if hash_update_file(&target)? == asset.sha256 {
            return Ok(target);
        }
    }
    let _ = fs::remove_file(&target);

    for attempt in 1..=3u32 {
        if cancelled.load(Ordering::Acquire) {
            return Err(cancelled_download_error());
        }
        let mut offset = repository.size(&partial);
        if offset > asset.size {
            let _ = fs::remove_file(&partial);
            offset = 0;
        }
        if offset < asset.size {
            let mut req = http
                .get(&asset.url)
                .header("User-Agent", "TwilightEcho-Updater")
                .header("Accept", "application/octet-stream")
                .header("Accept-Encoding", "identity");
            if offset > 0 {
                req = req.header("Range", format!("bytes={offset}-"));
            }

            let step: Result<(), UpdateError> = async {
                let locale = active_locale();
                let mut resp = await_or_cancel(
                    &cancelled,
                    &cancel_notify,
                    tokio::time::timeout(options.stall_timeout, req.send()),
                )
                .await?
                .map_err(|_| {
                    UpdateError::new(
                        AppUpdateErrorCode::Timeout,
                        locale.l(
                            "连接超时或下载长时间没有进度，请重试",
                            "Connection timed out or download stalled; please retry",
                        ),
                        true,
                    )
                })?
                .map_err(|e| UpdateError::new(AppUpdateErrorCode::Network, e.to_string(), true))?;

                let status = resp.status().as_u16();
                if status == 416 {
                    let _ = fs::remove_file(&partial);
                    return Err(UpdateError::new(
                        AppUpdateErrorCode::Http,
                        locale.l(
                            "下载缓存已失效，正在重新下载",
                            "Download cache expired; restarting download",
                        ),
                        true,
                    ));
                }
                if !resp.status().is_success() {
                    return Err(UpdateError::new(
                        AppUpdateErrorCode::Http,
                        if locale.is_en() {
                            format!("Update service returned HTTP {status}")
                        } else {
                            format!("更新服务返回 HTTP {status}")
                        },
                        status >= 500 || status == 408,
                    ));
                }

                if status == 206 {
                    let range_hdr = resp
                        .headers()
                        .get("content-range")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if !parse_and_validate_content_range(range_hdr, offset, asset.size) {
                        let _ = fs::remove_file(&partial);
                        return Err(UpdateError::new(
                            AppUpdateErrorCode::InvalidRelease,
                            locale.l(
                                "服务器返回的续传范围不正确，请重新下载",
                                "Server returned an invalid resume byte range; please download again",
                            ),
                            false,
                        ));
                    }
                } else if status == 200 {
                    offset = 0;
                } else {
                    return Err(UpdateError::new(
                        AppUpdateErrorCode::Http,
                        if locale.is_en() {
                            format!("Download service returned unexpected status HTTP {status}")
                        } else {
                            format!("下载服务返回意外状态 HTTP {status}")
                        },
                        false,
                    ));
                }

                let mut file = OpenOptions::new()
                    .create(true)
                    .write(true)
                    .append(offset > 0)
                    .truncate(offset == 0)
                    .open(&partial)
                    .map_err(|e| {
                        UpdateError::new(AppUpdateErrorCode::Disk, e.to_string(), false)
                    })?;

                let mut received = offset;
                let started = Instant::now();
                let mut last_emit = Instant::now() - Duration::from_millis(250);

                on_progress(AppUpdateProgress {
                    phase: AppUpdateProgressPhase::Downloading,
                    percent: ((received * 100) / asset.size).min(99) as u8,
                    received_bytes: received,
                    total_bytes: asset.size,
                    version: Some(asset.version.clone()),
                    asset_name: Some(asset.name.clone()),
                    attempt: Some(attempt),
                    message: Some(if offset > 0 {
                        locale.l("正在继续下载…", "Resuming download…").into()
                    } else {
                        locale.l("正在下载更新包…", "Downloading update…").into()
                    }),
                    ..Default::default()
                });

                loop {
                    if cancelled.load(Ordering::Acquire) {
                        return Err(cancelled_download_error());
                    }
                    let next_chunk = await_or_cancel(
                        &cancelled,
                        &cancel_notify,
                        tokio::time::timeout(options.stall_timeout, resp.chunk()),
                    )
                    .await?
                    .map_err(|_| {
                        UpdateError::new(
                            AppUpdateErrorCode::Timeout,
                            locale.l(
                                "下载长时间没有进度，请重试",
                                "Download stalled; please retry",
                            ),
                            true,
                        )
                    })?
                    .map_err(|e| {
                        UpdateError::new(AppUpdateErrorCode::Network, e.to_string(), true)
                    })?;

                    let Some(chunk) = next_chunk else {
                        break;
                    };
                    if received + (chunk.len() as u64) > asset.size {
                        let _ = fs::remove_file(&partial);
                        return Err(UpdateError::new(
                            AppUpdateErrorCode::InvalidRelease,
                            locale.l(
                                "安装包大小超过发布记录",
                                "Installer size exceeds release metadata",
                            ),
                            false,
                        ));
                    }
                    file.write_all(&chunk).map_err(|e| {
                        UpdateError::new(AppUpdateErrorCode::Disk, e.to_string(), false)
                    })?;
                    received += chunk.len() as u64;

                    let now = Instant::now();
                    if now.duration_since(last_emit) >= Duration::from_millis(250) {
                        last_emit = now;
                        let elapsed_s = now.duration_since(started).as_secs_f64().max(0.1);
                        let bps = (((received - offset) as f64) / elapsed_s).round() as u64;
                        let rem = NonZeroU64::new(bps)
                            .map(|rate| (asset.size - received).div_ceil(rate.get()));
                        on_progress(AppUpdateProgress {
                            phase: AppUpdateProgressPhase::Downloading,
                            percent: ((received * 100) / asset.size).min(99) as u8,
                            received_bytes: received,
                            total_bytes: asset.size,
                            version: Some(asset.version.clone()),
                            asset_name: Some(asset.name.clone()),
                            bytes_per_second: Some(bps),
                            remaining_seconds: rem,
                            attempt: Some(attempt),
                            ..Default::default()
                        });
                    }
                }
                file.sync_all().map_err(|e| {
                    UpdateError::new(AppUpdateErrorCode::Disk, e.to_string(), false)
                })?;

                if received != asset.size {
                    return Err(UpdateError::new(
                        AppUpdateErrorCode::Network,
                        locale.l(
                            "下载连接提前结束，将继续下载",
                            "Download connection closed early; continuing download",
                        ),
                        true,
                    ));
                }
                Ok(())
            }
            .await;

            if let Err(err) = step {
                if !err.retryable || attempt == 3 || cancelled.load(Ordering::Acquire) {
                    return Err(err);
                }
                on_progress(AppUpdateProgress {
                    phase: AppUpdateProgressPhase::Retrying,
                    percent: 0,
                    received_bytes: repository.size(&partial),
                    total_bytes: asset.size,
                    version: Some(asset.version.clone()),
                    asset_name: Some(asset.name.clone()),
                    attempt: Some(attempt),
                    message: Some(if active_locale().is_en() {
                        format!("{} ({attempt}/3)", err.message)
                    } else {
                        format!("{}（{attempt}/3）", err.message)
                    }),
                    ..Default::default()
                });
                await_or_cancel(
                    &cancelled,
                    &cancel_notify,
                    tokio::time::sleep(options.retry_delay_base * attempt),
                )
                .await?;
                continue;
            }
        }

        let locale = active_locale();
        on_progress(AppUpdateProgress {
            phase: AppUpdateProgressPhase::Verifying,
            percent: 100,
            received_bytes: asset.size,
            total_bytes: asset.size,
            version: Some(asset.version.clone()),
            asset_name: Some(asset.name.clone()),
            message: Some(locale.l("正在校验安装包…", "Verifying installer…").into()),
            ..Default::default()
        });
        let actual_hash = hash_update_file(&partial)?;
        if actual_hash != asset.sha256 {
            let _ = fs::remove_file(&partial);
            return Err(UpdateError::new(
                AppUpdateErrorCode::Checksum,
                locale.l(
                    "安装包校验失败（SHA-256 不匹配），已删除下载文件，请重新下载",
                    "Installer verification failed (SHA-256 mismatch); deleted file, please download again",
                ),
                false,
            ));
        }
        fs::rename(&partial, &target)
            .map_err(|e| UpdateError::new(AppUpdateErrorCode::Disk, e.to_string(), false))?;
        return Ok(target);
    }

    Err(UpdateError::new(
        AppUpdateErrorCode::Network,
        active_locale().l("下载失败，请重试", "Download failed; please retry"),
        true,
    ))
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Clone)]
struct DownloadControl {
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

/// High-level update manager coordinating state persistence, throttling, cancellation, and dual
/// SHA-256 verification before launching the NSIS installer.
pub struct AppUpdateManager {
    repository: AppUpdateRepository,
    releases: AppUpdateReleaseClient,
    http: reqwest::Client,
    current_version: String,
    arch: String,
    download_options: DownloadOptions,
    state: Mutex<AppUpdateSnapshot>,
    record: Mutex<UpdateRecord>,
    last_automatic_attempt_ms: Mutex<i64>,
    download_control: Mutex<Option<DownloadControl>>,
    op_lock: AsyncMutex<()>,
}

impl AppUpdateManager {
    pub fn new(
        directory: impl Into<PathBuf>,
        current_version: impl Into<String>,
        arch: impl Into<String>,
        releases: AppUpdateReleaseClient,
        download_options: DownloadOptions,
    ) -> Result<Self, UpdateError> {
        let http = reqwest::Client::builder()
            .user_agent("TwilightEcho-Updater")
            .build()
            .map_err(|e| UpdateError::new(AppUpdateErrorCode::Network, e.to_string(), true))?;
        let repository = AppUpdateRepository::new(directory);
        let mgr = Self {
            repository,
            releases,
            http,
            current_version: current_version.into(),
            arch: arch.into(),
            download_options,
            state: Mutex::new(AppUpdateSnapshot::default()),
            record: Mutex::new(UpdateRecord::default()),
            last_automatic_attempt_ms: Mutex::new(0),
            download_control: Mutex::new(None),
            op_lock: AsyncMutex::new(()),
        };
        mgr.restore();
        Ok(mgr)
    }

    fn set_notice(st: &mut AppUpdateSnapshot, kind: &str, version: &str) {
        if version.is_empty() {
            return;
        }
        let now = now_epoch_ms();
        if kind != "installed"
            && (st.preferences.skipped_version == version || st.preferences.remind_after > now)
        {
            return;
        }
        if st
            .notice
            .as_ref()
            .is_some_and(|n| n.kind == kind && n.version == version)
        {
            return;
        }
        st.notice = Some(UpdateNotice {
            id: format!("{kind}:{version}:{now}"),
            kind: kind.to_string(),
            version: version.to_string(),
        });
    }

    fn restore(&self) {
        let mut rec = self.repository.read();
        if self.releases.gpui_only {
            rec.asset = rec.asset.filter(|a|gpui_setup_name(&a.name,&self.arch));
            rec.ready = rec.ready.filter(|a|gpui_setup_name(&a.name,&self.arch));
            if rec.check.as_ref().and_then(|c|c.asset_name.as_deref()).is_some_and(|n| !gpui_setup_name(n,&self.arch)) {
                rec.check=None; rec.checked_at=0;
            }
        }
        if let Some(ref mut check) = rec.check {
            check.current_version = self.current_version.clone();
            check.has_update = check
                .latest_version
                .as_deref()
                .and_then(parse_app_version)
                .is_some()
                && compare_app_versions(
                    check.latest_version.as_deref().unwrap_or(""),
                    &self.current_version,
                )
                .unwrap_or(-1)
                    > 0;
        }
        let mut st = AppUpdateSnapshot {
            preferences: rec.preferences.clone(),
            checked_at: rec.checked_at,
            check: rec.check.clone(),
            ..Default::default()
        };
        if let Some(pending) = rec.pending_install.clone()
            && parse_app_version(&pending).is_some()
            && compare_app_versions(&self.current_version, &pending).unwrap_or(-1) >= 0
        {
            st.completed_version = Some(pending.clone());
            Self::set_notice(&mut st, "installed", &pending);
            rec.pending_install = None;
        } else {
            st.pending_install_version = rec.pending_install.clone();
        }
        if rec.asset.as_ref().is_some_and(|a| {
            compare_app_versions(&a.version, &self.current_version).unwrap_or(1) <= 0
        }) {
            rec.asset = None;
        }
        if rec.ready.as_ref().is_some_and(|a| {
            compare_app_versions(&a.version, &self.current_version).unwrap_or(1) <= 0
        }) {
            rec.ready = None;
        }

        let locale = active_locale();
        if let Some(cached) = rec.ready.clone().or_else(|| rec.asset.clone())
            && self.repository.size(&self.repository.installer(&cached)) > 0
        {
            let target = self.repository.installer(&cached);
            if hash_update_file(&target).is_ok_and(|h| h == cached.sha256) {
                rec.ready = Some(cached.clone());
                st.ready_version = Some(cached.version.clone());
                st.progress = AppUpdateProgress {
                    phase: AppUpdateProgressPhase::Ready,
                    percent: 100,
                    received_bytes: cached.size,
                    total_bytes: cached.size,
                    version: Some(cached.version),
                    asset_name: Some(cached.name),
                    installer_path: Some(target.to_string_lossy().into_owned()),
                    message: Some(
                        locale
                            .l("SHA-256 校验通过，可以安装", "SHA-256 verified; ready to install")
                            .into(),
                    ),
                    ..Default::default()
                };
            } else {
                rec.ready = None;
                self.repository.remove_asset_files(&cached);
                st.progress = AppUpdateProgress {
                    phase: AppUpdateProgressPhase::Error,
                    error: Some(
                        locale
                            .l(
                                "更新缓存校验失败，已清理，请重新下载",
                                "Cached update failed verification and was removed; please download again",
                            )
                            .into(),
                    ),
                    error_code: Some(AppUpdateErrorCode::Checksum),
                    ..Default::default()
                };
            }
        } else {
            rec.ready = None;
            if let Some(ref asset) = rec.asset {
                let partial = self.repository.size(&self.repository.partial(asset));
                if partial > 0 {
                    st.progress = AppUpdateProgress {
                        phase: AppUpdateProgressPhase::Cancelled,
                        percent: ((partial * 100) / asset.size.max(1)).min(99) as u8,
                        received_bytes: partial,
                        total_bytes: asset.size,
                        version: Some(asset.version.clone()),
                        asset_name: Some(asset.name.clone()),
                        message: Some(
                            locale
                                .l(
                                    "上次下载尚未完成，可以继续下载",
                                    "Previous download is incomplete and can be resumed",
                                )
                                .into(),
                        ),
                        ..Default::default()
                    };
                }
            }
        }
        let keep: Vec<&UpdateAsset> = rec.ready.iter().chain(rec.asset.iter()).collect();
        self.repository.cleanup(&keep);
        let _ = self.repository.write(&rec);
        st.revision = 1;
        *self.record.lock() = rec;
        *self.state.lock() = st;
    }

    pub fn snapshot(&self) -> AppUpdateSnapshot {
        self.state.lock().clone()
    }

    pub fn should_run_automatic_check(&self, now_ms: i64) -> bool {
        let st = self.state.lock();
        if !st.preferences.auto_check || st.checking {
            return false;
        }
        let last = *self.last_automatic_attempt_ms.lock();
        if now_ms - last < AUTO_CHECK_THROTTLE_MS {
            return false;
        }
        let interval_ms = i64::from(st.preferences.check_interval_hours) * 3_600_000;
        !(st.checked_at <= now_ms && now_ms - st.checked_at < interval_ms)
    }

    pub async fn check(&self, manual: bool) -> AppUpdateCheckResult {
        let Ok(_guard) = self.op_lock.try_lock() else {
            return AppUpdateCheckResult {
                has_update: false,
                current_version: self.current_version.clone(),
                error: Some(AppUpdateErrorCode::Busy),
                message: Some(
                    active_locale()
                        .l(
                            "请等待当前更新任务结束",
                            "Please wait for the current update task to finish",
                        )
                        .into(),
                ),
                ..Default::default()
            };
        };
        if !manual {
            *self.last_automatic_attempt_ms.lock() = now_epoch_ms();
        }
        let channel = {
            let mut st = self.state.lock();
            st.checking = true;
            st.revision += 1;
            st.preferences.channel
        };

        let result = self
            .releases
            .resolve(&self.current_version, channel, "win32", &self.arch)
            .await;

        let mut rec = self.record.lock();
        let mut st = self.state.lock();
        st.checking = false;
        st.revision += 1;

        match result {
            Ok((check, asset)) => {
                let now = now_epoch_ms();
                rec.asset = asset;
                rec.check = Some(check.clone());
                rec.checked_at = now;
                st.check = Some(check.clone());
                st.checked_at = now;
                if manual {
                    rec.preferences.skipped_version.clear();
                    rec.preferences.remind_after = 0;
                    st.preferences = rec.preferences.clone();
                }
                if !check.has_update {
                    st.notice = None;
                } else if !manual {
                    let version = rec
                        .ready
                        .as_ref()
                        .map(|r| r.version.as_str())
                        .or(check.latest_version.as_deref())
                        .unwrap_or("");
                    let kind = if rec.ready.is_some() {
                        "ready"
                    } else {
                        "available"
                    };
                    Self::set_notice(&mut st, kind, version);
                }
                if rec.ready.is_none()
                    && matches!(
                        st.progress.phase,
                        AppUpdateProgressPhase::Error
                            | AppUpdateProgressPhase::Cancelled
                            | AppUpdateProgressPhase::Paused
                    )
                {
                    st.progress = AppUpdateProgress::default();
                }
                if let Err(err) = self.repository.write(&rec) {
                    let failed = AppUpdateCheckResult {
                        has_update: false,
                        current_version: self.current_version.clone(),
                        error: Some(err.code),
                        message: Some(err.message),
                        ..Default::default()
                    };
                    st.check = Some(failed.clone());
                    return failed;
                }
                check
            }
            Err(err) => {
                rec.asset = None;
                let check = AppUpdateCheckResult {
                    has_update: false,
                    current_version: self.current_version.clone(),
                    error: Some(err.code),
                    message: Some(err.message),
                    ..Default::default()
                };
                st.check = Some(check.clone());
                check
            }
        }
    }

    /// Updates automatic check, channel, and interval preferences (`6 | 24 | 72` hours).
    pub fn set_preferences(
        &self,
        auto_check: Option<bool>,
        channel: Option<AppUpdateChannel>,
        check_interval_hours: Option<u32>,
    ) -> Result<AppUpdateSnapshot, UpdateError> {
        let locale = active_locale();
        let Ok(_guard) = self.op_lock.try_lock() else {
            return Err(UpdateError::new(
                AppUpdateErrorCode::Busy,
                locale.l(
                    "请等待当前更新任务结束",
                    "Please wait for the current update task to finish",
                ),
                false,
            ));
        };
        if let Some(hours) = check_interval_hours
            && ![6u32, 24, 72].contains(&hours)
        {
            return Err(UpdateError::new(
                AppUpdateErrorCode::InvalidRelease,
                locale.l("无效的更新设置", "Invalid update settings"),
                false,
            ));
        }
        let mut rec = self.record.lock();
        let mut st = self.state.lock();
        let prev_rec = rec.clone();
        let mut next = rec.preferences.clone();
        if let Some(v) = auto_check {
            next.auto_check = v;
        }
        if let Some(c) = channel {
            next.channel = c;
        }
        if let Some(h) = check_interval_hours {
            next.check_interval_hours = h;
        }
        let changed_channel = next.channel != rec.preferences.channel;
        if changed_channel {
            next.skipped_version.clear();
            next.remind_after = 0;
            rec.asset = None;
            rec.check = None;
            rec.checked_at = 0;
        }
        rec.preferences = next.clone();
        if let Err(err) = self.repository.write(&rec) {
            *rec = prev_rec;
            return Err(err);
        }
        st.preferences = next;
        if changed_channel {
            st.check = None;
            st.checked_at = 0;
            st.notice = None;
        }
        st.revision += 1;
        Ok(st.clone())
    }

    /// Dismisses the active update notice (`skip = true` skips this version; `false` reminds in 24h).
    pub fn dismiss_notice(&self, skip: bool) -> Result<AppUpdateSnapshot, UpdateError> {
        let mut rec = self.record.lock();
        let mut st = self.state.lock();
        let version = st
            .notice
            .as_ref()
            .map(|n| n.version.clone())
            .or_else(|| st.ready_version.clone())
            .or_else(|| st.check.as_ref().and_then(|c| c.latest_version.clone()));
        let Some(version) = version else {
            return Ok(st.clone());
        };
        let prev_prefs = rec.preferences.clone();
        if skip {
            rec.preferences.skipped_version = version;
        } else {
            rec.preferences.remind_after = now_epoch_ms() + 24 * 3_600_000;
        }
        if let Err(err) = self.repository.write(&rec) {
            rec.preferences = prev_prefs;
            return Err(err);
        }
        st.preferences = rec.preferences.clone();
        st.notice = None;
        st.revision += 1;
        Ok(st.clone())
    }

    pub fn cancel_download(&self) -> bool {
        let notify = {
            let guard = self.download_control.lock();
            if let Some(ctrl) = guard.as_ref()
                && !ctrl.cancel.swap(true, Ordering::AcqRel)
            {
                ctrl.pause.store(false, Ordering::Release);
                Some(ctrl.notify.clone())
            } else {
                None
            }
        };
        if let Some(notify) = notify {
            notify.notify_waiters();
            let mut st = self.state.lock();
            st.progress.phase = AppUpdateProgressPhase::Cancelling;
            st.progress.message = Some(
                active_locale()
                    .l(
                        "正在取消，已下载部分将保留…",
                        "Cancelling; downloaded data will be kept…",
                    )
                    .into(),
            );
            st.revision += 1;
            return true;
        }
        false
    }

    /// Pauses an active download while preserving the `.part` file for HTTP `Range` resumption.
    pub fn pause_download(&self) -> bool {
        let notify = {
            let guard = self.download_control.lock();
            if let Some(ctrl) = guard.as_ref()
                && !ctrl.cancel.swap(true, Ordering::AcqRel)
            {
                ctrl.pause.store(true, Ordering::Release);
                Some(ctrl.notify.clone())
            } else {
                None
            }
        };
        if let Some(notify) = notify {
            notify.notify_waiters();
            let mut st = self.state.lock();
            st.progress.phase = AppUpdateProgressPhase::Cancelling;
            st.progress.message = Some(
                active_locale()
                    .l(
                        "正在暂停，已下载部分将保留…",
                        "Pausing; downloaded data will be kept…",
                    )
                    .into(),
            );
            st.revision += 1;
            return true;
        }
        false
    }

    pub async fn download(&self) -> Result<PathBuf, UpdateError> {
        let locale = active_locale();
        let Ok(_guard) = self.op_lock.try_lock() else {
            return Err(UpdateError::new(
                AppUpdateErrorCode::Busy,
                locale.l(
                    "请等待当前更新任务结束",
                    "Please wait for the current update task to finish",
                ),
                false,
            ));
        };
        let asset = {
            let rec = self.record.lock();
            rec.asset.clone().or_else(|| rec.ready.clone())
        }
        .ok_or_else(|| {
            UpdateError::new(
                AppUpdateErrorCode::NoAsset,
                locale.l(
                    "请先检查更新，获取可校验的安装包",
                    "Check for updates first to obtain a verifiable installer",
                ),
                false,
            )
        })?;

        let cancel = Arc::new(AtomicBool::new(false));
        let pause = Arc::new(AtomicBool::new(false));
        let notify = Arc::new(Notify::new());
        *self.download_control.lock() = Some(DownloadControl {
            cancel: cancel.clone(),
            pause: pause.clone(),
            notify: notify.clone(),
        });

        {
            let mut st = self.state.lock();
            st.progress = AppUpdateProgress {
                phase: AppUpdateProgressPhase::Resolving,
                percent: 0,
                received_bytes: 0,
                total_bytes: asset.size,
                version: Some(asset.version.clone()),
                asset_name: Some(asset.name.clone()),
                message: Some(locale.l("正在准备下载…", "Preparing download…").into()),
                ..Default::default()
            };
            st.revision += 1;
        }

        let res = download_verified_update_with_notify(
            &asset,
            &self.repository,
            &self.http,
            cancel.clone(),
            notify,
            |prog| {
                let mut st = self.state.lock();
                st.progress = prog;
                st.revision += 1;
            },
            self.download_options.clone(),
        )
        .await;

        *self.download_control.lock() = None;
        let locale = active_locale();
        match res {
            Ok(path) => {
                let mut rec = self.record.lock();
                rec.ready = Some(asset.clone());
                let _ = self.repository.write(&rec);
                self.repository.cleanup(&[&asset]);
                let mut st = self.state.lock();
                st.ready_version = Some(asset.version.clone());
                Self::set_notice(&mut st, "ready", &asset.version);
                st.progress = AppUpdateProgress {
                    phase: AppUpdateProgressPhase::Ready,
                    percent: 100,
                    received_bytes: asset.size,
                    total_bytes: asset.size,
                    version: Some(asset.version),
                    asset_name: Some(asset.name),
                    installer_path: Some(path.to_string_lossy().into_owned()),
                    message: Some(
                        locale
                            .l("SHA-256 校验通过，可以安装", "SHA-256 verified; ready to install")
                            .into(),
                    ),
                    ..Default::default()
                };
                st.revision += 1;
                Ok(path)
            }
            Err(err) => {
                let mut st = self.state.lock();
                if cancel.load(Ordering::Acquire) {
                    if pause.load(Ordering::Acquire) {
                        st.progress.phase = AppUpdateProgressPhase::Paused;
                        st.progress.message = Some(
                            locale
                                .l(
                                    "已暂停下载，已保留续传进度",
                                    "Download paused; resume progress saved",
                                )
                                .into(),
                        );
                    } else {
                        st.progress.phase = AppUpdateProgressPhase::Cancelled;
                        st.progress.message = Some(
                            locale
                                .l(
                                    "已取消下载，已保留续传进度",
                                    "Download cancelled; resume progress saved",
                                )
                                .into(),
                        );
                    }
                    st.progress.error = None;
                    st.progress.error_code = None;
                    st.progress.bytes_per_second = None;
                    st.progress.remaining_seconds = None;
                } else {
                    st.progress.phase = AppUpdateProgressPhase::Error;
                    st.progress.error = Some(err.message.clone());
                    st.progress.error_code = Some(err.code);
                }
                st.revision += 1;
                Err(err)
            }
        }
    }

    /// Secondary SHA-256 gate immediately prior to spawning the installer executable.
    pub fn verify_before_install(&self) -> Result<PathBuf, UpdateError> {
        let locale = active_locale();
        let ready = self.record.lock().ready.clone().ok_or_else(|| {
            UpdateError::new(
                AppUpdateErrorCode::NoAsset,
                locale.l(
                    "尚未下载并校验安装包",
                    "No verified installer has been downloaded yet",
                ),
                false,
            )
        })?;
        let path = self.repository.installer(&ready);
        if self.repository.size(&path) != ready.size {
            let mut rec = self.record.lock();
            rec.ready = None;
            let _ = self.repository.write(&rec);
            self.repository.remove_asset_files(&ready);
            let mut st = self.state.lock();
            st.ready_version = None;
            st.revision += 1;
            return Err(UpdateError::new(
                AppUpdateErrorCode::Checksum,
                locale.l(
                    "安装包文件大小异常，请重新下载",
                    "Installer file size mismatch; please download again",
                ),
                false,
            ));
        }
        let actual = hash_update_file(&path)?;
        if actual != ready.sha256 {
            let mut rec = self.record.lock();
            rec.ready = None;
            let _ = self.repository.write(&rec);
            self.repository.remove_asset_files(&ready);
            let mut st = self.state.lock();
            st.ready_version = None;
            st.revision += 1;
            return Err(UpdateError::new(
                AppUpdateErrorCode::Checksum,
                locale.l(
                    "安装前 SHA-256 校验失败，已清理损坏安装包",
                    "Pre-install SHA-256 verification failed; damaged installer removed",
                ),
                false,
            ));
        }
        let mut rec = self.record.lock();
        rec.pending_install = Some(ready.version);
        self.repository.write(&rec)?;
        Ok(path)
    }

    /// Verifies the cached installer SHA-256 and launches it via `launcher`, rolling back
    /// `pending_install` on failure.
    pub fn launch_installer_with<F>(&self, launcher: F) -> Result<(), UpdateError>
    where
        F: FnOnce(&Path) -> Result<(), String>,
    {
        let locale = active_locale();
        let Ok(_guard) = self.op_lock.try_lock() else {
            return Err(UpdateError::new(
                AppUpdateErrorCode::Busy,
                locale.l(
                    "请等待当前更新任务结束",
                    "Please wait for the current update task to finish",
                ),
                false,
            ));
        };
        if let Some(ready) = self.record.lock().ready.clone() {
            let mut st = self.state.lock();
            st.progress = AppUpdateProgress {
                phase: AppUpdateProgressPhase::Installing,
                percent: 100,
                received_bytes: ready.size,
                total_bytes: ready.size,
                version: Some(ready.version),
                asset_name: Some(ready.name),
                message: Some(
                    locale
                        .l(
                            "正在校验并启动安装程序…",
                            "Verifying and launching installer…",
                        )
                        .into(),
                ),
                ..Default::default()
            };
            st.revision += 1;
        }
        let path = match self.verify_before_install() {
            Ok(p) => p,
            Err(err) => {
                let mut st = self.state.lock();
                st.progress.phase = AppUpdateProgressPhase::Error;
                st.progress.error = Some(err.message.clone());
                st.progress.error_code = Some(err.code);
                st.revision += 1;
                return Err(err);
            }
        };
        if let Err(msg) = launcher(&path) {
            {
                let mut rec = self.record.lock();
                rec.pending_install = None;
                let _ = self.repository.write(&rec);
            }
            let err = UpdateError::new(
                AppUpdateErrorCode::Install,
                if locale.is_en() {
                    format!("Failed to launch installer: {msg}")
                } else {
                    format!("无法启动安装程序：{msg}")
                },
                false,
            );
            let mut st = self.state.lock();
            st.pending_install_version = None;
            st.progress.phase = AppUpdateProgressPhase::Error;
            st.progress.error = Some(err.message.clone());
            st.progress.error_code = Some(err.code);
            st.revision += 1;
            return Err(err);
        }
        let pending = self.record.lock().pending_install.clone();
        let mut st = self.state.lock();
        st.pending_install_version = pending;
        st.revision += 1;
        Ok(())
    }

    /// Verifies the cached installer SHA-256 and launches it with Windows `ShellExecuteW("open")`,
    /// rolling back `pending_install` on failure.
    pub fn launch_installer(&self) -> Result<(), UpdateError> {
        self.launch_installer_with(shell_open_installer)
    }
}

fn shell_open_installer(path: &Path) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
    #[cfg(windows)]
    {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows_core::{PCWSTR, w};

    let path_w = crate::error::to_wide_null(&path.to_string_lossy());
    let hinst = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(path_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (hinst.0 as isize) <= 32 {
        Err(format!("ShellExecuteW failed with code {}", hinst.0 as isize))
    } else {
        Ok(())
    }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct TempDirGuard(PathBuf);
    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "twilight-win32-upd-{label}-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn native_release_uses_only_its_architecture_and_own_installer() {
        let client=AppUpdateReleaseClient::github_default().unwrap().for_gpui_desktop();
        let release=|names:&[&str]|serde_json::from_value::<GithubReleaseLike>(serde_json::json!({
            "tag_name":"v2.1.0","assets":names.iter().map(|n|serde_json::json!({"name":n,"size":4,"digest":format!("sha256:{}","a".repeat(64)),"browser_download_url":format!("https://github.com/test/releases/download/v2.1.0/{n}")})).collect::<Vec<_>>()
        })).unwrap();
        let mut names=vec!["TwilightEcho-x64-setup.exe","TwilightEcho-GPUI-x64-preview.zip","TwilightEcho-GPUI-arm64-setup.exe","twilight-echo-gpui.exe"];
        let (check,asset)=client.resolve_release(release(&names),"1.0.0",AppUpdateChannel::Stable,"win32","x64").await.unwrap();
        assert_eq!(check.error, Some(AppUpdateErrorCode::NoAsset));
        assert!(asset.is_none());
        names.push("TwilightEcho-GPUI-2.1.0-x64-setup.exe");
        let (check,asset)=client.resolve_release(release(&names),"1.0.0",AppUpdateChannel::Stable,"win32","x64").await.unwrap();
        assert!(check.has_update && check.has_checksum==Some(true));
        assert_eq!(asset.unwrap().name,names[4]);
    }

    #[tokio::test]
    async fn native_channel_skips_a_newer_electron_only_release() {
        let release = |tag:&str,name:&str| serde_json::json!({"tag_name":tag,"assets":[{
            "name":name,"size":4,"digest":format!("sha256:{}","c".repeat(64)),
            "browser_download_url":format!("https://github.com/test/releases/download/{tag}/{name}")}]});
        let latest=release("v3.0.0","TwilightEcho-x64-setup.exe");
        let list=serde_json::json!([latest, release("v2.0.0","TwilightEcho-GPUI-2.0.0-x64-setup.exe")]);
        let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address=listener.local_addr().unwrap();
        let server=tokio::spawn(async move {
            for (path,response) in [("/latest",latest),("/releases",list)] {
                let (mut stream,_)=listener.accept().await.unwrap();let mut request=[0u8;4096];
                let n=stream.read(&mut request).await.unwrap();
                assert!(String::from_utf8_lossy(&request[..n]).starts_with(&format!("GET {path} ")));
                let body=response.to_string();
                stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            }
        });
        let client=AppUpdateReleaseClient::new_allow_http_for_test(format!("http://{address}/latest"),format!("http://{address}/releases")).unwrap().for_gpui_desktop();
        let (status,asset)=client.resolve("1.0.0",AppUpdateChannel::Stable,"win32","x64").await.unwrap();
        assert_eq!(status.latest_version.as_deref(),Some("2.0.0"));
        assert_eq!(asset.unwrap().name,"TwilightEcho-GPUI-2.0.0-x64-setup.exe");
        server.await.unwrap();
    }

    #[test]
    fn native_cache_handoff_copies_schedule_only_and_keeps_legacy_state() {
        let dir=TempDirGuard::new("gpui-update-prefs");
        let old=AppUpdateRepository::new(dir.0.join("updates"));
        let next=AppUpdateRepository::new(dir.0.join("gpui-updates"));
        let mut legacy=UpdateRecord::default();
        legacy.pending_install=Some("9.0.0".into());
        legacy.preferences.auto_check=false;
        legacy.preferences.channel=AppUpdateChannel::Preview;
        legacy.preferences.check_interval_hours=72;
        legacy.preferences.skipped_version="9.0.0".into();
        old.write(&legacy).unwrap();
        initialize_gpui_update_preferences(&dir.0,&next.directory).unwrap();
        let mut prefs=next.read().preferences;
        assert!(!prefs.auto_check && prefs.channel==AppUpdateChannel::Preview);
        assert_eq!(prefs.check_interval_hours,72);
        assert!(prefs.skipped_version.is_empty() && next.read().pending_install.is_none());
        assert_eq!(old.read(),legacy);
        prefs.channel=AppUpdateChannel::Stable;
        next.write(&UpdateRecord{preferences:prefs,..Default::default()}).unwrap();
        initialize_gpui_update_preferences(&dir.0,&next.directory).unwrap();
        assert_eq!(next.read().preferences.channel,AppUpdateChannel::Stable);
    }
    #[test]
    fn semver_ordering_asset_selection_and_checksum_extraction() {
        assert_eq!(compare_app_versions("1.10.0", "1.2.0").unwrap(), 1);
        assert_eq!(compare_app_versions("1.2.0", "1.2.0-beta.1").unwrap(), 1);
        assert_eq!(
            compare_app_versions("1.2.0-beta.10", "1.2.0-beta.2").unwrap(),
            1
        );
        assert!(parse_app_version("1.2.3-01").is_none());

        let assets = vec![
            GithubAssetLike {
                name: Some("TwilightEcho-arm64-setup.exe".into()),
                size: Some(100),
                browser_download_url: Some("https://example.com/arm64.exe".into()),
                content_type: None,
                digest: None,
            },
            GithubAssetLike {
                name: Some("TwilightEcho-x64-portable.exe".into()),
                size: Some(100),
                browser_download_url: Some("https://example.com/portable.exe".into()),
                content_type: None,
                digest: None,
            },
            GithubAssetLike {
                name: Some("TwilightEcho-x64-setup.exe".into()),
                size: Some(100),
                browser_download_url: Some("https://example.com/setup.exe".into()),
                content_type: None,
                digest: Some(
                    "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                        .into(),
                ),
            },
        ];
        let picked = pick_windows_asset(&assets, "x64").unwrap();
        assert_eq!(picked.name.as_deref(), Some("TwilightEcho-x64-setup.exe"));
        assert_eq!(
            extract_asset_digest_sha256(picked.digest.as_deref()).as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );

        let body = "Checksums:\n`TwilightEcho-x64-setup.exe` sha256 `aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa`\n";
        assert_eq!(
            extract_checksum_from_body(body, "TwilightEcho-x64-setup.exe").as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
    }

    #[tokio::test]
    async fn etag_304_resumable_part_download_and_sha256_verification() {
        let dir = TempDirGuard::new("resume");
        let payload = b"TWILIGHT-ECHO-UPDATER-PAYLOAD-0123456789ABCDEF".to_vec();
        let expected_sha = hex::encode(Sha256::digest(&payload));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload_srv = payload.clone();
        let expected_sha_srv = expected_sha.clone();

        let srv = tokio::spawn(async move {
            let mut latest_calls = 0usize;
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                if first_line.starts_with("GET /latest ") {
                    latest_calls += 1;
                    if latest_calls == 2
                        && req
                            .to_ascii_lowercase()
                            .contains("if-none-match: \"etag-1\"")
                    {
                        sock.write_all(b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n")
                            .await
                            .unwrap();
                        continue;
                    }
                    let json = format!(
                        r#"{{"tag_name":"v9.9.9","draft":false,"prerelease":false,"html_url":"https://github.com/Px-asen/Twilight_Echo/releases/tag/v9.9.9","body":"ok","assets":[{{"name":"TwilightEcho-x64-setup.exe","size":{},"browser_download_url":"http://{}/setup.exe","digest":"sha256:{}"}}]}}"#,
                        payload_srv.len(),
                        addr,
                        expected_sha_srv
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nETag: \"etag-1\"\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        json.len(),
                        json
                    );
                    sock.write_all(resp.as_bytes()).await.unwrap();
                } else if first_line.starts_with("GET /setup.exe ") {
                    // Verify client sends Range: bytes=10- and respond with 206 Partial Content
                    assert!(
                        req.to_ascii_lowercase().contains("range: bytes=10-"),
                        "expected Range resume header, got:\n{req}"
                    );
                    let slice = &payload_srv[10..];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 10-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload_srv.len() - 1,
                        payload_srv.len(),
                        slice.len()
                    );
                    sock.write_all(hdr.as_bytes()).await.unwrap();
                    sock.write_all(slice).await.unwrap();
                }
            }
        });

        let client = AppUpdateReleaseClient::new_allow_http_for_test(
            format!("http://{addr}/latest"),
            format!("http://{addr}/releases"),
        )
        .unwrap();
        let mgr = AppUpdateManager::new(
            &dir.0,
            "1.0.0",
            "x64",
            client,
            DownloadOptions {
                stall_timeout: Duration::from_secs(5),
                retry_delay_base: Duration::from_millis(10),
            },
        )
        .unwrap();

        // 1. Check release -> gets v9.9.9 with ETag
        let check1 = mgr.check(true).await;
        assert!(check1.has_update);
        assert_eq!(check1.latest_version.as_deref(), Some("9.9.9"));

        // 2. Second check hits 304 Not Modified cache
        let check2 = mgr.check(false).await;
        assert!(check2.has_update);

        // Pre-seed first 10 bytes into .part to verify Range resume!
        let asset = mgr.record.lock().asset.clone().unwrap();
        let partial_path = mgr.repository.partial(&asset);
        fs::write(&partial_path, &payload[..10]).unwrap();

        let final_path = mgr.download().await.expect("resumable download");
        assert_eq!(fs::read(&final_path).unwrap(), payload);
        assert!(!partial_path.exists());

        // Dual verification before install
        let verified_install = mgr.verify_before_install().expect("verify_before_install");
        assert_eq!(verified_install, final_path);

        srv.await.unwrap();
    }

    #[tokio::test]
    async fn preferences_dismiss_restore_part_and_launch_rollback_behave_accurately() {
        let dir = TempDirGuard::new("prefs-restore-rollback");
        let payload = b"UPDATER-BINARY-PAYLOAD-FOR-PREFS-AND-ROLLBACK".to_vec();
        let expected_sha = hex::encode(Sha256::digest(&payload));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload_srv = payload.clone();
        let sha_srv = expected_sha.clone();

        let srv = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await.unwrap();
                let json = format!(
                    r#"{{"tag_name":"v2.5.0","draft":false,"prerelease":false,"html_url":"https://github.com/Px-asen/Twilight_Echo/releases/tag/v2.5.0","body":"notes","assets":[{{"name":"TwilightEcho-x64-setup.exe","size":{},"browser_download_url":"http://{}/setup.exe","digest":"sha256:{}"}}]}}"#,
                    payload_srv.len(),
                    addr,
                    sha_srv
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json.len(),
                    json
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let client = AppUpdateReleaseClient::new_allow_http_for_test(
            format!("http://{addr}/latest"),
            format!("http://{addr}/releases"),
        )
        .unwrap();
        let mgr = AppUpdateManager::new(
            &dir.0,
            "1.0.0",
            "x64",
            client,
            DownloadOptions::default(),
        )
        .unwrap();

        // Reject invalid interval
        let err = mgr
            .set_preferences(None, None, Some(12))
            .expect_err("invalid interval must fail");
        assert_eq!(err.code, AppUpdateErrorCode::InvalidRelease);

        // Automatic check sets `available` notice
        let chk = mgr.check(false).await;
        assert!(chk.has_update);
        assert_eq!(
            mgr.snapshot().notice.as_ref().map(|n| n.kind.as_str()),
            Some("available")
        );

        // Dismiss with skip -> sets skipped_version and suppresses auto-check notice
        let snap_skip = mgr.dismiss_notice(true).expect("dismiss skip");
        assert_eq!(snap_skip.preferences.skipped_version, "2.5.0");
        assert!(snap_skip.notice.is_none());

        let _ = mgr.check(false).await;
        assert!(
            mgr.snapshot().notice.is_none(),
            "skipped version must suppress auto-check notice"
        );

        // Switching channel clears skipped_version, check, checked_at, notice
        let snap_chan = mgr
            .set_preferences(Some(false), Some(AppUpdateChannel::Preview), Some(72))
            .expect("switch channel");
        assert!(!snap_chan.preferences.auto_check);
        assert_eq!(snap_chan.preferences.channel, AppUpdateChannel::Preview);
        assert_eq!(snap_chan.preferences.check_interval_hours, 72);
        assert!(snap_chan.preferences.skipped_version.is_empty());
        assert!(snap_chan.check.is_none());
        assert_eq!(snap_chan.checked_at, 0);

        srv.await.unwrap();

        // Verify restore() surfaces partial .part download progress
        let asset = UpdateAsset {
            version: "2.5.0".into(),
            name: "TwilightEcho-x64-setup.exe".into(),
            size: payload.len() as u64,
            url: "https://example.com/setup.exe".into(),
            sha256: expected_sha.clone(),
        };
        let repo = AppUpdateRepository::new(&dir.0);
        let mut rec = repo.read();
        rec.asset = Some(asset.clone());
        rec.ready = None;
        repo.write(&rec).unwrap();
        fs::write(repo.partial(&asset), &payload[..12]).unwrap();

        let client2 = AppUpdateReleaseClient::new_allow_http_for_test(
            format!("http://{addr}/latest"),
            format!("http://{addr}/releases"),
        )
        .unwrap();
        let mgr2 = AppUpdateManager::new(
            &dir.0,
            "1.0.0",
            "x64",
            client2,
            DownloadOptions::default(),
        )
        .unwrap();
        let restored = mgr2.snapshot();
        assert_eq!(restored.progress.phase, AppUpdateProgressPhase::Cancelled);
        assert_eq!(restored.progress.received_bytes, 12);
        assert_eq!(restored.progress.total_bytes, payload.len() as u64);

        // Put complete verified installer into repo and verify launch_installer_with rollback
        fs::write(repo.installer(&asset), &payload).unwrap();
        let mut rec2 = repo.read();
        rec2.ready = Some(asset.clone());
        repo.write(&rec2).unwrap();

        let client3 = AppUpdateReleaseClient::new_allow_http_for_test(
            format!("http://{addr}/latest"),
            format!("http://{addr}/releases"),
        )
        .unwrap();
        let mgr3 = AppUpdateManager::new(
            &dir.0,
            "1.0.0",
            "x64",
            client3,
            DownloadOptions::default(),
        )
        .unwrap();
        assert_eq!(mgr3.snapshot().progress.phase, AppUpdateProgressPhase::Ready);

        let launch_err = mgr3
            .launch_installer_with(|_| Err("access denied".into()))
            .expect_err("simulated launch failure");
        assert_eq!(launch_err.code, AppUpdateErrorCode::Install);
        assert!(mgr3.snapshot().pending_install_version.is_none());
        assert!(repo.read().pending_install.is_none());

        mgr3.launch_installer_with(|_| Ok(()))
            .expect("simulated launch success");
        assert_eq!(
            mgr3.snapshot().pending_install_version.as_deref(),
            Some("2.5.0")
        );
        assert_eq!(repo.read().pending_install.as_deref(), Some("2.5.0"));
    }

    #[tokio::test]
    async fn github_default_rejects_http_urls_in_production_resolve() {
        let client = AppUpdateReleaseClient::github_default().expect("github_default");
        assert!(!client.allow_http_for_test);

        for url in [
            "http://127.0.0.1:8080/TwilightEcho-x64-setup.exe",
            "http://localhost:8080/TwilightEcho-x64-setup.exe",
        ] {
            let release = GithubReleaseLike {
                tag_name: Some("v9.9.9".into()),
                draft: Some(false),
                prerelease: Some(false),
                html_url: Some("https://github.com/Px-asen/Twilight_Echo/releases/tag/v9.9.9".into()),
                body: Some("notes".into()),
                published_at: None,
                assets: vec![GithubAssetLike {
                    name: Some("TwilightEcho-x64-setup.exe".into()),
                    size: Some(128),
                    browser_download_url: Some(url.into()),
                    content_type: None,
                    digest: Some(format!("sha256:{}", "a".repeat(64))),
                }],
            };
            let err = client
                .resolve_release(release, "1.0.0", AppUpdateChannel::Stable, "win32", "x64")
                .await
                .expect_err("production client must reject plaintext http asset URLs");
            assert_eq!(err.code, AppUpdateErrorCode::InvalidRelease);
        }

        // Also ensure AppUpdateReleaseClient::new (non-test constructor) enforces https://
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await.unwrap();
            let json = format!(
                r#"{{"tag_name":"v9.9.9","draft":false,"prerelease":false,"html_url":"https://github.com/Px-asen/Twilight_Echo/releases/tag/v9.9.9","body":"notes","assets":[{{"name":"TwilightEcho-x64-setup.exe","size":128,"browser_download_url":"http://{}/setup.exe","digest":"sha256:{}"}}]}}"#,
                addr,
                "b".repeat(64)
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                json.len(),
                json
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });
        let strict_client = AppUpdateReleaseClient::new(
            format!("http://{addr}/latest"),
            format!("http://{addr}/releases"),
        )
        .unwrap();
        let err = strict_client
            .resolve("1.0.0", AppUpdateChannel::Stable, "win32", "x64")
            .await
            .expect_err("AppUpdateReleaseClient::new must reject http://127.0.0.1: asset URLs");
        assert_eq!(err.code, AppUpdateErrorCode::InvalidRelease);
        srv.await.unwrap();
    }

    #[tokio::test]
    async fn concurrent_check_dismiss_notice_and_set_preferences_never_deadlocks() {
        let dir = TempDirGuard::new("lock-order-stress");
        let sha = "c".repeat(64);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = stop.clone();

        let srv = tokio::spawn(async move {
            while !stop_srv.load(Ordering::Acquire) {
                let Ok(Ok((mut sock, _))) =
                    tokio::time::timeout(Duration::from_millis(25), listener.accept()).await
                else {
                    continue;
                };
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let json = format!(
                    r#"{{"tag_name":"v3.0.0","draft":false,"prerelease":false,"html_url":"https://github.com/Px-asen/Twilight_Echo/releases/tag/v3.0.0","body":"notes","assets":[{{"name":"TwilightEcho-x64-setup.exe","size":128,"browser_download_url":"http://{}/setup.exe","digest":"sha256:{}"}}]}}"#,
                    addr, sha
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json.len(),
                    json
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let client = AppUpdateReleaseClient::new_allow_http_for_test(
            format!("http://{addr}/latest"),
            format!("http://{addr}/releases"),
        )
        .unwrap();
        let mgr = Arc::new(
            AppUpdateManager::new(&dir.0, "1.0.0", "x64", client, DownloadOptions::default())
                .unwrap(),
        );

        let mgr_check = mgr.clone();
        let check_task = tokio::spawn(async move {
            for i in 0..30 {
                let _ = mgr_check.check(i % 2 == 0).await;
            }
        });

        let mgr_sync = mgr.clone();
        let sync_thread = std::thread::spawn(move || {
            for i in 0..60 {
                let _ = mgr_sync.dismiss_notice(i % 2 == 0);
                let _ = mgr_sync.set_preferences(
                    Some(i % 3 == 0),
                    Some(if i % 2 == 0 {
                        AppUpdateChannel::Stable
                    } else {
                        AppUpdateChannel::Preview
                    }),
                    Some(24),
                );
                let _ = mgr_sync.snapshot();
            }
        });

        tokio::time::timeout(Duration::from_secs(10), check_task)
            .await
            .expect("concurrent check must not deadlock")
            .expect("check task join");
        sync_thread.join().expect("sync thread must not deadlock");
        stop.store(true, Ordering::Release);
        let _ = srv.await;
    }

    #[tokio::test]
    async fn cancel_download_aborts_stalled_http_response_within_200ms() {
        let dir = TempDirGuard::new("cancel-stall");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let payload_len = 4096usize;
        let expected_sha = hex::encode(Sha256::digest(vec![b'x'; payload_len]));

        let (stalled_tx, stalled_rx) = tokio::sync::oneshot::channel::<()>();
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await.unwrap();
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {payload_len}\r\nConnection: close\r\n\r\n"
            );
            sock.write_all(hdr.as_bytes()).await.unwrap();
            sock.write_all(&[b'x'; 64]).await.unwrap();
            sock.flush().await.unwrap();
            let _ = stalled_tx.send(());
            // Hold the TCP stream open without sending remaining bytes to simulate a stalled stream.
            tokio::time::sleep(Duration::from_secs(10)).await;
        });

        let client = AppUpdateReleaseClient::new_allow_http_for_test(
            format!("http://{addr}/latest"),
            format!("http://{addr}/releases"),
        )
        .unwrap();
        let mgr = Arc::new(
            AppUpdateManager::new(
                &dir.0,
                "1.0.0",
                "x64",
                client,
                DownloadOptions {
                    stall_timeout: Duration::from_secs(15),
                    retry_delay_base: Duration::from_secs(5),
                },
            )
            .unwrap(),
        );
        {
            let mut rec = mgr.record.lock();
            rec.asset = Some(UpdateAsset {
                version: "9.9.9".into(),
                name: "TwilightEcho-x64-setup.exe".into(),
                size: payload_len as u64,
                url: format!("http://{addr}/setup.exe"),
                sha256: expected_sha,
            });
        }

        let mgr_dl = mgr.clone();
        let dl_handle = tokio::spawn(async move { mgr_dl.download().await });
        stalled_rx.await.unwrap();
        // Give reqwest a brief moment to enter resp.chunk()
        tokio::time::sleep(Duration::from_millis(20)).await;

        let cancel_started = Instant::now();
        assert!(mgr.cancel_download(), "cancel_download must succeed while active");
        let dl_res = tokio::time::timeout(Duration::from_millis(500), dl_handle)
            .await
            .expect("stalled download must abort immediately on cancel")
            .expect("download task join");
        let elapsed = cancel_started.elapsed();
        assert!(dl_res.is_err());
        assert!(
            elapsed < Duration::from_millis(200),
            "cancel_download took {elapsed:?}, expected < 200ms"
        );
        assert_eq!(mgr.snapshot().progress.phase, AppUpdateProgressPhase::Cancelled);
        srv.abort();
    }
}
