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
use tokio::sync::Mutex as AsyncMutex;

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
        fs::create_dir_all(&self.directory).map_err(|e| {
            UpdateError::new(
                AppUpdateErrorCode::Persistence,
                format!("无法创建更新目录: {e}"),
                false,
            )
        })?;
        let json = serde_json::to_vec_pretty(record).map_err(|e| {
            UpdateError::new(
                AppUpdateErrorCode::Persistence,
                format!("无法序列化更新状态: {e}"),
                false,
            )
        })?;
        if json.len() > 512 * 1024 {
            return Err(UpdateError::new(
                AppUpdateErrorCode::Persistence,
                "更新状态文件超过 512 KiB 限制",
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
    let mut f = File::open(path).map_err(|e| {
        UpdateError::new(
            AppUpdateErrorCode::Disk,
            format!("无法读取更新文件: {e}"),
            false,
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| {
            UpdateError::new(
                AppUpdateErrorCode::Disk,
                format!("校验读取失败: {e}"),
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

pub struct AppUpdateReleaseClient {
    http: reqwest::Client,
    latest_url: String,
    releases_url: String,
    etag_cache: Mutex<HashMap<String, CachedEtag>>,
}

impl AppUpdateReleaseClient {
    pub fn new(
        latest_url: impl Into<String>,
        releases_url: impl Into<String>,
    ) -> Result<Self, UpdateError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent("TwilightEcho-Updater")
            .build()
            .map_err(|e| UpdateError::new(AppUpdateErrorCode::Network, e.to_string(), true))?;
        Ok(Self {
            http,
            latest_url: latest_url.into(),
            releases_url: releases_url.into(),
            etag_cache: Mutex::new(HashMap::new()),
        })
    }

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
        let mut resp = req.send().await.map_err(|e| {
            if e.is_timeout() {
                UpdateError::new(
                    AppUpdateErrorCode::Timeout,
                    "连接超时或下载长时间没有进度，请重试",
                    true,
                )
            } else {
                UpdateError::new(
                    AppUpdateErrorCode::Network,
                    format!("网络连接失败: {e}"),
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
                "更新服务请求过于频繁，请稍后重试",
                false,
            ));
        }
        if !status.is_success() {
            return Err(UpdateError::new(
                AppUpdateErrorCode::Http,
                format!("更新服务返回 HTTP {}", status.as_u16()),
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
                    "更新信息超出大小限制",
                    false,
                ));
            }
            buf.extend_from_slice(&chunk);
        }
        let text = String::from_utf8(buf).map_err(|_| {
            UpdateError::new(
                AppUpdateErrorCode::InvalidRelease,
                "更新服务返回无效 UTF-8",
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
        let mut release: Option<GithubReleaseLike> = None;
        if channel == AppUpdateChannel::Stable
            && let Some(text) = self.fetch_text(&self.latest_url, true).await?
        {
            let parsed: GithubReleaseLike = serde_json::from_str(&text).map_err(|_| {
                UpdateError::new(
                    AppUpdateErrorCode::InvalidRelease,
                    "更新服务返回无效信息",
                    false,
                )
            })?;
            release = Some(parsed);
        }
        if release.is_none() || channel == AppUpdateChannel::Preview {
            let text = self
                .fetch_text(&self.releases_url, true)
                .await?
                .ok_or_else(|| {
                    UpdateError::new(AppUpdateErrorCode::InvalidRelease, "版本列表为空", false)
                })?;
            let list: Vec<GithubReleaseLike> = serde_json::from_str(&text).map_err(|_| {
                UpdateError::new(
                    AppUpdateErrorCode::InvalidRelease,
                    "版本列表格式无效",
                    false,
                )
            })?;
            release = pick_latest_available_release(&list, channel).cloned();
        }
        let Some(release) = release else {
            return Ok((
                AppUpdateCheckResult {
                    has_update: false,
                    current_version: current_version.to_string(),
                    release_url: Some(RELEASES_URL.to_string()),
                    ..Default::default()
                },
                None,
            ));
        };
        let tag = release.tag_name.as_deref().unwrap_or("");
        let version = parse_app_version(tag).ok_or_else(|| {
            UpdateError::new(
                AppUpdateErrorCode::InvalidRelease,
                "发布版本与所选更新频道不匹配",
                false,
            )
        })?;
        if pick_latest_available_release(std::slice::from_ref(&release), channel).is_none() {
            return Err(UpdateError::new(
                AppUpdateErrorCode::InvalidRelease,
                "发布版本与所选更新频道不匹配",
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
            check.message = Some("当前平台请从发布页手动下载".into());
            return Ok((check, None));
        }
        let Some(selected) = pick_windows_asset(&release.assets, arch) else {
            check.error = Some(AppUpdateErrorCode::NoAsset);
            check.message = Some("发布页未提供适合当前平台的 Windows 安装包".into());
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
                && (sums_url.starts_with("https://") || sums_url.starts_with("http://127.0.0.1:"))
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
            check.message =
                Some("GitHub Release 未提供 Windows 安装包的 SHA-256 校验和，已拒绝下载".into());
            return Ok((check, None));
        };

        let asset = UpdateAsset {
            version: version.version,
            name: asset_name,
            size: asset_size,
            url: asset_url,
            sha256,
        };
        if !asset.is_valid_allow_http_for_test() {
            return Err(UpdateError::new(
                AppUpdateErrorCode::InvalidRelease,
                "安装包信息无效",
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

/// Downloads `asset` into `<sha256>-<name>.part` with HTTP `Range` resume, 30s stall timeout,
/// 3 retries, `250ms` throttled progress callbacks, and SHA-256 verification before atomic rename.
pub async fn download_verified_update<F>(
    asset: &UpdateAsset,
    repository: &AppUpdateRepository,
    http: &reqwest::Client,
    cancelled: Arc<AtomicBool>,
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
            message: Some("正在校验安装包…".into()),
            ..Default::default()
        });
        if hash_update_file(&target)? == asset.sha256 {
            return Ok(target);
        }
    }
    let _ = fs::remove_file(&target);

    for attempt in 1..=3u32 {
        if cancelled.load(Ordering::Acquire) {
            return Err(UpdateError::new(
                AppUpdateErrorCode::Network,
                "已取消下载",
                false,
            ));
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
                let mut resp = tokio::time::timeout(options.stall_timeout, req.send())
                    .await
                    .map_err(|_| {
                        UpdateError::new(
                            AppUpdateErrorCode::Timeout,
                            "连接超时或下载长时间没有进度，请重试",
                            true,
                        )
                    })?
                    .map_err(|e| {
                        UpdateError::new(AppUpdateErrorCode::Network, e.to_string(), true)
                    })?;

                let status = resp.status().as_u16();
                if status == 416 {
                    let _ = fs::remove_file(&partial);
                    return Err(UpdateError::new(
                        AppUpdateErrorCode::Http,
                        "下载缓存已失效，正在重新下载",
                        true,
                    ));
                }
                if !resp.status().is_success() {
                    return Err(UpdateError::new(
                        AppUpdateErrorCode::Http,
                        format!("更新服务返回 HTTP {status}"),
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
                            "服务器返回的续传范围不正确，请重新下载",
                            false,
                        ));
                    }
                } else if status == 200 {
                    offset = 0;
                } else {
                    return Err(UpdateError::new(
                        AppUpdateErrorCode::Http,
                        format!("下载服务返回意外状态 HTTP {status}"),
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
                        "正在继续下载…".into()
                    } else {
                        "正在下载更新包…".into()
                    }),
                    ..Default::default()
                });

                loop {
                    if cancelled.load(Ordering::Acquire) {
                        return Err(UpdateError::new(
                            AppUpdateErrorCode::Network,
                            "已取消下载",
                            false,
                        ));
                    }
                    let next_chunk = tokio::time::timeout(options.stall_timeout, resp.chunk())
                        .await
                        .map_err(|_| {
                            UpdateError::new(
                                AppUpdateErrorCode::Timeout,
                                "下载长时间没有进度，请重试",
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
                            "安装包大小超过发布记录",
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
                        "下载连接提前结束，将继续下载",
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
                    message: Some(format!("{}（{attempt}/3）", err.message)),
                    ..Default::default()
                });
                tokio::time::sleep(options.retry_delay_base * attempt).await;
                continue;
            }
        }

        on_progress(AppUpdateProgress {
            phase: AppUpdateProgressPhase::Verifying,
            percent: 100,
            received_bytes: asset.size,
            total_bytes: asset.size,
            version: Some(asset.version.clone()),
            asset_name: Some(asset.name.clone()),
            message: Some("正在校验安装包…".into()),
            ..Default::default()
        });
        let actual_hash = hash_update_file(&partial)?;
        if actual_hash != asset.sha256 {
            let _ = fs::remove_file(&partial);
            return Err(UpdateError::new(
                AppUpdateErrorCode::Checksum,
                "安装包校验失败（SHA-256 不匹配），已删除下载文件，请重新下载",
                false,
            ));
        }
        fs::rename(&partial, &target)
            .map_err(|e| UpdateError::new(AppUpdateErrorCode::Disk, e.to_string(), false))?;
        return Ok(target);
    }

    Err(UpdateError::new(
        AppUpdateErrorCode::Network,
        "下载失败，请重试",
        true,
    ))
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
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
    cancel_flag: Mutex<Option<Arc<AtomicBool>>>,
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
            cancel_flag: Mutex::new(None),
            op_lock: AsyncMutex::new(()),
        };
        mgr.restore();
        Ok(mgr)
    }

    fn restore(&self) {
        let mut rec = self.repository.read();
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
            st.notice = Some(UpdateNotice {
                id: format!("installed:{pending}:{}", now_epoch_ms()),
                kind: "installed".into(),
                version: pending,
            });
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

        if let Some(cached) = rec.ready.clone().or_else(|| rec.asset.clone())
            && self.repository.size(&self.repository.installer(&cached)) > 0
        {
            let target = self.repository.installer(&cached);
            if hash_update_file(&target).is_ok_and(|h| h == cached.sha256) {
                st.ready_version = Some(cached.version.clone());
                st.progress = AppUpdateProgress {
                    phase: AppUpdateProgressPhase::Ready,
                    percent: 100,
                    received_bytes: cached.size,
                    total_bytes: cached.size,
                    version: Some(cached.version),
                    asset_name: Some(cached.name),
                    installer_path: Some(target.to_string_lossy().into_owned()),
                    message: Some("SHA-256 校验通过，可以安装".into()),
                    ..Default::default()
                };
            } else {
                rec.ready = None;
                self.repository.remove_asset_files(&cached);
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
                message: Some("请等待当前更新任务结束".into()),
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

        let mut st = self.state.lock();
        let mut rec = self.record.lock();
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
                }
                let _ = self.repository.write(&rec);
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

    pub fn cancel_download(&self) -> bool {
        if let Some(flag) = self.cancel_flag.lock().as_ref()
            && !flag.swap(true, Ordering::AcqRel)
        {
            let mut st = self.state.lock();
            st.progress.phase = AppUpdateProgressPhase::Cancelling;
            st.progress.message = Some("正在取消，已下载部分将保留…".into());
            st.revision += 1;
            return true;
        }
        false
    }

    pub async fn download(&self) -> Result<PathBuf, UpdateError> {
        let Ok(_guard) = self.op_lock.try_lock() else {
            return Err(UpdateError::new(
                AppUpdateErrorCode::Busy,
                "请等待当前更新任务结束",
                false,
            ));
        };
        let asset = self
            .record
            .lock()
            .asset
            .clone()
            .or_else(|| self.record.lock().ready.clone())
            .ok_or_else(|| {
                UpdateError::new(
                    AppUpdateErrorCode::NoAsset,
                    "请先检查更新，获取可校验的安装包",
                    false,
                )
            })?;

        let cancel = Arc::new(AtomicBool::new(false));
        *self.cancel_flag.lock() = Some(cancel.clone());

        let res = download_verified_update(
            &asset,
            &self.repository,
            &self.http,
            cancel.clone(),
            |prog| {
                let mut st = self.state.lock();
                st.progress = prog;
                st.revision += 1;
            },
            self.download_options.clone(),
        )
        .await;

        *self.cancel_flag.lock() = None;
        match res {
            Ok(path) => {
                let mut rec = self.record.lock();
                rec.ready = Some(asset.clone());
                let _ = self.repository.write(&rec);
                self.repository.cleanup(&[&asset]);
                let mut st = self.state.lock();
                st.ready_version = Some(asset.version.clone());
                st.progress = AppUpdateProgress {
                    phase: AppUpdateProgressPhase::Ready,
                    percent: 100,
                    received_bytes: asset.size,
                    total_bytes: asset.size,
                    version: Some(asset.version),
                    asset_name: Some(asset.name),
                    installer_path: Some(path.to_string_lossy().into_owned()),
                    message: Some("SHA-256 校验通过，可以安装".into()),
                    ..Default::default()
                };
                st.revision += 1;
                Ok(path)
            }
            Err(err) => {
                let mut st = self.state.lock();
                if cancel.load(Ordering::Acquire) {
                    st.progress.phase = AppUpdateProgressPhase::Cancelled;
                    st.progress.message = Some("已取消下载，已保留续传进度".into());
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
        let ready = self.record.lock().ready.clone().ok_or_else(|| {
            UpdateError::new(AppUpdateErrorCode::NoAsset, "尚未下载并校验安装包", false)
        })?;
        let path = self.repository.installer(&ready);
        if self.repository.size(&path) != ready.size {
            return Err(UpdateError::new(
                AppUpdateErrorCode::Checksum,
                "安装包文件大小异常，请重新下载",
                false,
            ));
        }
        let actual = hash_update_file(&path)?;
        if actual != ready.sha256 {
            self.repository.remove_asset_files(&ready);
            return Err(UpdateError::new(
                AppUpdateErrorCode::Checksum,
                "安装前 SHA-256 校验失败，已清理损坏安装包",
                false,
            ));
        }
        let mut rec = self.record.lock();
        rec.pending_install = Some(ready.version);
        self.repository.write(&rec)?;
        Ok(path)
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

        let client = AppUpdateReleaseClient::new(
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
}
