//! Shared network source domain contracts, path normalization, ID derivation,
//! and profile redaction matching `src/shared/networkSources.ts` and `src/core/network/`.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::vault::SecureValueEnvelope;

/// Supported audio file extensions for network entry classification.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "flac", "mp3", "m4a", "aac", "ogg", "opus", "wav", "ape", "wv", "dsf", "dff", "dsd",
];

/// Maximum remote path byte length permitted by `normalize_remote_path`.
pub const MAX_REMOTE_PATH_BYTES: usize = 4096;

/// Maximum depth and entry limits during recursive network source scanning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkScanLimits {
    pub max_depth: usize,
    pub max_entries: usize,
}

/// Default scan limits matching `NETWORK_SCAN_LIMITS` in `sourcesManager.ts`.
pub const NETWORK_SCAN_LIMITS: NetworkScanLimits = NetworkScanLimits {
    max_depth: 24,
    max_entries: 100_000,
};

/// Maximum number of profiles allowed in `profiles.json`.
pub const MAX_NETWORK_PROFILES: usize = 256;

/// Maximum serialized byte size of `profiles.json` (`1 MiB`).
pub const MAX_NETWORK_PROFILES_FILE_BYTES: usize = 1024 * 1024;

/// Maximum encrypted credential payload size (`16 KiB`).
pub const MAX_ENCRYPTED_CREDENTIAL_BYTES: usize = 16 * 1024;

/// Maximum number of pinned directory bookmarks per profile.
pub const MAX_BOOKMARKS: usize = 50;

/// Maximum serialized byte size of `library.json` (`64 MiB`).
pub const MAX_NETWORK_LIBRARY_BYTES: usize = 64 * 1024 * 1024;

/// Supported remote network protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetworkProtocol {
    Webdav,
    Ftp,
    Ftps,
    Sftp,
    Scp,
    Smb,
    Nfs,
    Dlna,
}

impl NetworkProtocol {
    /// Returns the lowercase wire identifier of this protocol.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Webdav => "webdav",
            Self::Ftp => "ftp",
            Self::Ftps => "ftps",
            Self::Sftp => "sftp",
            Self::Scp => "scp",
            Self::Smb => "smb",
            Self::Nfs => "nfs",
            Self::Dlna => "dlna",
        }
    }

    /// Default TCP port when omitted on a profile, if well-known.
    #[must_use]
    pub const fn default_port(self, webdav_scheme: Option<WebdavScheme>) -> Option<u16> {
        match self {
            Self::Webdav => match webdav_scheme {
                Some(WebdavScheme::Https) => Some(443),
                Some(WebdavScheme::Http) | None => Some(80),
            },
            Self::Ftp | Self::Ftps => Some(21),
            Self::Sftp | Self::Scp => Some(22),
            Self::Smb => Some(445),
            Self::Nfs => Some(2049),
            Self::Dlna => None,
        }
    }
}

impl fmt::Display for NetworkProtocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for NetworkProtocol {
    type Err = NetworkError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "webdav" => Ok(Self::Webdav),
            "ftp" => Ok(Self::Ftp),
            "ftps" => Ok(Self::Ftps),
            "sftp" => Ok(Self::Sftp),
            "scp" => Ok(Self::Scp),
            "smb" => Ok(Self::Smb),
            "nfs" => Ok(Self::Nfs),
            "dlna" => Ok(Self::Dlna),
            other => Err(NetworkError::source(
                NetworkSourceErrorCode::UnsupportedProtocol,
                format!("unsupported network protocol '{other}'"),
            )),
        }
    }
}

/// Explicit scheme selector for WebDAV profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebdavScheme {
    Http,
    Https,
}

/// Authentication method for a network source profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum NetworkCredentialKind {
    #[default]
    Anonymous,
    Password,
    PrivateKey,
}

/// Plaintext authentication credentials resolved at runtime from the vault or user input.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum NetworkAuth {
    #[default]
    Anonymous,
    Password {
        username: String,
        password: String,
    },
    PrivateKey {
        username: String,
        private_key_path: String,
        passphrase: Option<String>,
    },
}

/// Non-secret credential metadata paired with optional encrypted secret envelopes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetworkCredentialRef {
    #[serde(default)]
    pub kind: NetworkCredentialKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default)]
    pub has_password: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_key_path: Option<String>,
    #[serde(default)]
    pub has_passphrase: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "encryptedPassword"
    )]
    pub password_encrypted: Option<SecureValueEnvelope>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "encryptedPassphrase"
    )]
    pub passphrase_encrypted: Option<SecureValueEnvelope>,
}

impl NetworkCredentialRef {
    /// Returns a redacted copy with encrypted secret envelopes stripped for IPC/UI display.
    #[must_use]
    pub fn redacted(&self) -> Self {
        Self {
            kind: self.kind,
            username: self.username.clone(),
            has_password: self.has_password || self.password_encrypted.is_some(),
            private_key_path: self.private_key_path.clone(),
            has_passphrase: self.has_passphrase || self.passphrase_encrypted.is_some(),
            password_encrypted: None,
            passphrase_encrypted: None,
        }
    }
}

/// Connection & transfer options on a network source profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSourceOptions {
    #[serde(default = "default_read_only")]
    pub read_only: bool,
    #[serde(default = "default_connect_timeout_ms")]
    pub connect_timeout_ms: u64,
    #[serde(default = "default_transfer_timeout_ms")]
    pub transfer_timeout_ms: u64,
    #[serde(default = "default_max_concurrent_transfers")]
    pub max_concurrent_transfers: usize,
    #[serde(default)]
    pub allow_self_signed_tls: bool,
}

const fn default_read_only() -> bool {
    true
}

const fn default_connect_timeout_ms() -> u64 {
    10_000
}

const fn default_transfer_timeout_ms() -> u64 {
    60_000
}

const fn default_max_concurrent_transfers() -> usize {
    2
}

impl Default for NetworkSourceOptions {
    fn default() -> Self {
        Self {
            read_only: default_read_only(),
            connect_timeout_ms: default_connect_timeout_ms(),
            transfer_timeout_ms: default_transfer_timeout_ms(),
            max_concurrent_transfers: default_max_concurrent_transfers(),
            allow_self_signed_tls: false,
        }
    }
}

/// Persisted remote network source profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSourceProfile {
    pub id: String,
    pub name: String,
    pub protocol: NetworkProtocol,
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default = "default_base_path")]
    pub base_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webdav_scheme: Option<WebdavScheme>,
    #[serde(default)]
    pub options: NetworkSourceOptions,
    #[serde(default)]
    pub bookmarks: Vec<String>,
    #[serde(default)]
    pub credential: NetworkCredentialRef,
    pub created_at: String,
    pub updated_at: String,
}

fn default_base_path() -> String {
    "/".to_owned()
}

/// Summary view of a profile with secret envelopes redacted.
pub type NetworkSourceProfileSummary = NetworkSourceProfile;

/// Input payload for creating or updating a network source profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSourceProfileInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub protocol: NetworkProtocol,
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webdav_scheme: Option<WebdavScheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<NetworkSourceOptions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bookmarks: Option<Vec<String>>,
    #[serde(default)]
    pub credential_kind: NetworkCredentialKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_key_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
}

impl NetworkSourceProfileInput {
    /// Interpret the desktop form's endpoint and root without embedding credentials in a URL.
    pub fn normalize_desktop_endpoint(mut self) -> NetworkResult<Self> {
        let invalid = |msg: &str| {
            NetworkError::source(NetworkSourceErrorCode::InvalidProfile, msg.to_owned())
        };
        let host = self.host.trim();
        if host.contains('@') {
            return Err(invalid("请在凭据栏填写用户名和密码"));
        }
        if host.contains("://") {
            let url = url::Url::parse(host).map_err(|_| invalid("主机地址格式不正确"))?;
            if !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(invalid("主机地址不能包含凭据、查询参数或片段"));
            }
            if !matches!(url.scheme(), "https" | "http")
                || !matches!(
                    self.protocol,
                    NetworkProtocol::Webdav | NetworkProtocol::Dlna
                )
            {
                return Err(invalid("地址与所选协议不匹配"));
            }
            let hostname = url
                .host_str()
                .ok_or_else(|| invalid("主机名不能为空"))?
                .to_owned();
            if self.protocol == NetworkProtocol::Dlna {
                self.device_url = Some(url.to_string());
            } else {
                self.webdav_scheme = Some(if url.scheme() == "https" {
                    WebdavScheme::Https
                } else {
                    WebdavScheme::Http
                });
                if url.path() != "/" {
                    if self
                        .base_path
                        .as_deref()
                        .is_some_and(|p| !p.is_empty() && p != "/")
                    {
                        return Err(invalid("请只在根目录或 URL 中指定一次路径"));
                    }
                    self.base_path = Some(url.path().to_owned());
                }
            }
            if self.port.is_some() && url.port().is_some() && self.port != url.port() {
                return Err(invalid("URL 与端口栏的端口不一致"));
            }
            self.port = self.port.or(url.port());
            self.host = hostname;
        }
        let root = self.base_path.as_deref().unwrap_or("/");
        if self.protocol == NetworkProtocol::Smb {
            let mut parts = root.trim_start_matches('/').splitn(2, '/');
            self.share_name = parts.next().filter(|s| !s.is_empty()).map(str::to_owned);
            self.base_path = Some(format!("/{}", parts.next().unwrap_or("")));
        } else if self.protocol == NetworkProtocol::Nfs {
            self.export_path = Some(root.to_owned());
            self.base_path = Some("/".into());
        }
        Ok(self)
    }
}

/// Remote filesystem entry classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetworkEntryKind {
    Audio,
    Folder,
    Other,
}

/// Enriched audio metadata and technical stream parameters for a remote entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetworkEntryMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artists: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(alias = "duration")]
    pub duration_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit_depth: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate_kbps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u32>,
    #[serde(default)]
    pub has_cover: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enriched_at: Option<String>,
}

/// Discovered entry on a remote network source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkEntry {
    pub id: String,
    pub profile_id: String,
    pub protocol: NetworkProtocol,
    pub remote_path: String,
    pub parent_path: String,
    pub name: String,
    pub kind: NetworkEntryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<NetworkEntryMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback_url: Option<String>,
}

/// Playback strategy returned when resolving a `NetworkEntry`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NetworkPlaybackMode {
    DirectUrl,
    CachedFile,
    Stream,
}

/// Resolved playback target for a `NetworkEntry`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkPlaybackPlan {
    pub mode: NetworkPlaybackMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    pub entry: NetworkEntry,
}

/// Normalizes a remote POSIX-style path.
///
/// Mirrors `normalizeRemotePath` in `src/core/network/networkPath.ts`:
/// converts `\`, guarantees leading `/`, collapses empty/`.` segments, and
/// rejects `..`, control characters, or paths exceeding `4096` bytes.
pub fn normalize_remote_path(raw: &str) -> NetworkResult<String> {
    if raw.len() > MAX_REMOTE_PATH_BYTES {
        return Err(NetworkError::InvalidInput(format!(
            "remote path exceeds {MAX_REMOTE_PATH_BYTES} bytes"
        )));
    }
    if raw.chars().any(|ch| ch == '\0' || ch.is_control()) {
        return Err(NetworkError::InvalidInput(
            "remote path contains control characters".to_owned(),
        ));
    }
    let normalized_slashes = raw.replace('\\', "/");
    let mut parts = Vec::new();
    for segment in normalized_slashes.split('/') {
        let trimmed = segment.trim();
        if trimmed.is_empty() || trimmed == "." {
            continue;
        }
        if trimmed == ".." {
            return Err(NetworkError::InvalidInput(
                "remote path cannot contain '..' traversal segments".to_owned(),
            ));
        }
        parts.push(trimmed);
    }
    let out = if parts.is_empty() {
        "/".to_owned()
    } else {
        format!("/{}", parts.join("/"))
    };
    if out.len() > MAX_REMOTE_PATH_BYTES {
        return Err(NetworkError::InvalidInput(format!(
            "normalized remote path exceeds {MAX_REMOTE_PATH_BYTES} bytes"
        )));
    }
    Ok(out)
}

/// Joins and normalizes two remote path components safely.
pub fn join_remote_path(base: &str, child: &str) -> NetworkResult<String> {
    let base_norm = normalize_remote_path(base)?;
    if child.trim().is_empty() || child.trim() == "." {
        return Ok(base_norm);
    }
    let trimmed_child = child.trim().trim_start_matches(['/', '\\']);
    if trimmed_child.is_empty() {
        return Ok(base_norm);
    }
    let joined = if base_norm == "/" {
        format!("/{trimmed_child}")
    } else {
        format!("{base_norm}/{trimmed_child}")
    };
    normalize_remote_path(&joined)
}

/// Computes the normalized parent directory of a normalized remote path.
#[must_use]
pub fn parent_remote_path(normalized_path: &str) -> String {
    let clean = normalized_path.trim_end_matches('/');
    if clean.is_empty() {
        return "/".to_owned();
    }
    match clean.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(idx) => clean[..idx].to_owned(),
    }
}

/// Builds the deterministic `NetworkEntry.id` SHA-256 hex digest:
/// `sha256("${protocol}\0${profileId}\0${normalizedRemotePath}")`.
pub fn build_network_entry_id(
    protocol: NetworkProtocol,
    profile_id: &str,
    remote_path: &str,
) -> NetworkResult<String> {
    let normalized = normalize_remote_path(remote_path)?;
    let mut hasher = Sha256::new();
    hasher.update(protocol.as_str().as_bytes());
    hasher.update([0]);
    hasher.update(profile_id.as_bytes());
    hasher.update([0]);
    hasher.update(normalized.as_bytes());
    let digest = hasher.finalize();
    Ok(hex_encode_lower(&digest))
}

/// Formats bytes as lowercase hexadecimal.
#[must_use]
pub(crate) fn hex_encode_lower(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Returns a sanitized profile copy with all encrypted secret fields cleared.
#[must_use]
pub fn redact_profile(profile: &NetworkSourceProfile) -> NetworkSourceProfileSummary {
    let mut redacted = profile.clone();
    redacted.credential = profile.credential.redacted();
    redacted
}

/// Extracts the lowercase file extension without a leading dot, if present.
#[must_use]
pub fn extension_lower(name: &str) -> Option<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (_, ext) = base.rsplit_once('.')?;
    if ext.is_empty() {
        None
    } else {
        Some(ext.to_ascii_lowercase())
    }
}

/// Returns `true` when `name` ends with a supported network audio extension.
#[must_use]
pub fn is_supported_audio_extension(name: &str) -> bool {
    extension_lower(name).is_some_and(|ext| AUDIO_EXTENSIONS.contains(&ext.as_str()))
}

/// Classifies a remote entry as `Folder`, `Audio`, or `Other`.
#[must_use]
pub fn infer_entry_kind(
    is_directory: bool,
    name: &str,
    mime_type: Option<&str>,
) -> NetworkEntryKind {
    if is_directory {
        return NetworkEntryKind::Folder;
    }
    if is_supported_audio_extension(name) {
        return NetworkEntryKind::Audio;
    }
    if let Some(mime) = mime_type
        && mime.trim().to_ascii_lowercase().starts_with("audio/")
    {
        return NetworkEntryKind::Audio;
    }
    NetworkEntryKind::Other
}

/// Infers a best-effort MIME type from a filename when the protocol did not provide one.
#[must_use]
pub fn infer_mime_type_from_name(name: &str) -> Option<&'static str> {
    match extension_lower(name).as_deref() {
        Some("flac") => Some("audio/flac"),
        Some("mp3") => Some("audio/mpeg"),
        Some("m4a") | Some("aac") => Some("audio/mp4"),
        Some("ogg") | Some("opus") => Some("audio/ogg"),
        Some("wav") => Some("audio/wav"),
        Some("ape") => Some("audio/x-ape"),
        Some("wv") => Some("audio/x-wavpack"),
        Some("dsf") | Some("dff") | Some("dsd") => Some("audio/dsd"),
        _ => None,
    }
}
