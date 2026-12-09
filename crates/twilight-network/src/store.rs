//! Atomic JSON persistence for network profiles (`profiles.json`), scanned network
//! libraries (`library.json`), and Electron-compatible versioned envelopes.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, parse_json_with_nesting_limit,
    write_json_value_atomic,
};
use uuid::Uuid;

use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::types::{
    MAX_BOOKMARKS, MAX_ENCRYPTED_CREDENTIAL_BYTES, MAX_NETWORK_LIBRARY_BYTES, MAX_NETWORK_PROFILES,
    MAX_NETWORK_PROFILES_FILE_BYTES, NetworkAuth, NetworkCredentialKind, NetworkCredentialRef,
    NetworkEntry, NetworkEntryKind, NetworkSourceOptions, NetworkSourceProfile,
    NetworkSourceProfileInput, NetworkSourceProfileSummary, normalize_remote_path, redact_profile,
};
use crate::vault::CredentialCodec;

const CREDENTIAL_SCOPE: &str = "network-sources";
const VERSIONED_ENVELOPE_VERSION: u32 = 2;

/// Electron `VersionedDataStore` outer JSON envelope (`version: 2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionedDataEnvelope<T> {
    pub version: u32,
    pub revision: u64,
    pub saved_at: String,
    pub data: T,
}

async fn load_json_async<T>(
    path: PathBuf,
    label: &'static str,
    max_bytes: usize,
) -> NetworkResult<Option<T>>
where
    T: DeserializeOwned + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let options = JsonFileOptions { label, max_bytes };
        match load_json_file_with_backup(&path, options, |_| true)? {
            JsonFileLoadResult::Missing => Ok(None),
            JsonFileLoadResult::Loaded(val) | JsonFileLoadResult::Recovered { value: val, .. } => {
                Ok(Some(val))
            }
        }
    })
    .await
    .map_err(|err| NetworkError::source(NetworkSourceErrorCode::Network, err.to_string()))?
}

async fn write_json_async<T>(
    path: PathBuf,
    label: &'static str,
    max_bytes: usize,
    value: T,
    revoke: bool,
) -> NetworkResult<()>
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    tokio::task::spawn_blocking(move || {
        let options = JsonFileOptions { label, max_bytes };
        if revoke {twilight_media::atomic_json::write_json_value_after_revocation(&path,&value,options,|_|true)?;}
        else {write_json_value_atomic(&path, &value, options, |_| true)?;}
        Ok::<_, NetworkError>(())
    })
    .await
    .map_err(|err| NetworkError::source(NetworkSourceErrorCode::Network, err.to_string()))?
}

/// Loads either a versioned (`{ version: 2, revision, savedAt, data }`) or legacy bare JSON
/// store file with `.bak` recovery, validating `max_bytes`.
pub async fn load_versioned_or_legacy<T>(
    path: &Path,
    max_bytes: usize,
) -> NetworkResult<(Option<T>, u64)>
where
    T: DeserializeOwned,
{
    let value_opt: Option<Value> =
        match load_json_async(path.to_path_buf(), "versioned-store", max_bytes).await {
            Ok(res) => res,
            Err(NetworkError::Media(twilight_media::MediaError::PersistentJsonCorrupt(_))) => {
                return Ok((None, 0));
            }
            Err(err) => return Err(err),
        };
    let Some(value) = value_opt else {
        return Ok((None, 0));
    };

    if value.get("version").and_then(Value::as_u64) == Some(u64::from(VERSIONED_ENVELOPE_VERSION))
        && value.get("data").is_some()
    {
        let env: VersionedDataEnvelope<T> = serde_json::from_value(value)?;
        return Ok((Some(env.data), env.revision));
    }
    let data: T = serde_json::from_value(value)?;
    Ok((Some(data), 0))
}

/// Atomically writes `data` wrapped in `{ version: 2, revision, savedAt, data }`.
pub async fn save_versioned_json<T>(
    path: &Path,
    revision: u64,
    data: &T,
    max_bytes: usize,
) -> NetworkResult<()>
where
    T: Serialize,
{
    let envelope = VersionedDataEnvelope {
        version: VERSIONED_ENVELOPE_VERSION,
        revision,
        saved_at: Utc::now().to_rfc3339(),
        data,
    };
    let val = serde_json::to_value(&envelope)?;
    write_json_async(path.to_path_buf(), "versioned-store", max_bytes, val,false).await
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ProfilesFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<u32>,
    #[serde(default)]
    profiles: Vec<NetworkSourceProfile>,
}

/// Persistent manager for `profiles.json`, bookmark pins, and encrypted credential envelopes.
#[derive(Clone)]
pub struct NetworkProfileStore {
    file_path: PathBuf,
    codec: Arc<dyn CredentialCodec>,
}

impl NetworkProfileStore {
    /// Creates a store backed by `file_path` and `codec`.
    #[must_use]
    pub fn new(file_path: impl Into<PathBuf>, codec: Arc<dyn CredentialCodec>) -> Self {
        Self {
            file_path: file_path.into(),
            codec,
        }
    }

    /// Returns the path of `profiles.json`.
    #[must_use]
    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    /// Lists all profiles with encrypted credentials stripped.
    pub async fn list_redacted(&self) -> NetworkResult<Vec<NetworkSourceProfileSummary>> {
        let profiles = self.load_all_internal().await?;
        Ok(profiles.iter().map(redact_profile).collect())
    }

    /// Returns one redacted profile by ID.
    pub async fn get_redacted(
        &self,
        profile_id: &str,
    ) -> NetworkResult<Option<NetworkSourceProfileSummary>> {
        let profiles = self.load_all_internal().await?;
        Ok(profiles
            .iter()
            .find(|p| p.id == profile_id)
            .map(redact_profile))
    }

    /// Loads one full profile (including encrypted credential envelopes) by ID.
    pub async fn get_full(&self, profile_id: &str) -> NetworkResult<Option<NetworkSourceProfile>> {
        let profiles = self.load_all_internal().await?;
        Ok(profiles.into_iter().find(|p| p.id == profile_id))
    }

    /// Creates a new profile, seals secrets via the vault, and writes `profiles.json` atomically.
    pub async fn create_profile(
        &self,
        input: NetworkSourceProfileInput,
    ) -> NetworkResult<NetworkSourceProfileSummary> {
        let mut profiles = self.load_all_internal().await?;
        if profiles.len() >= MAX_NETWORK_PROFILES {
            return Err(NetworkError::LimitExceeded(format!(
                "maximum network source profile count ({MAX_NETWORK_PROFILES}) reached"
            )));
        }

        let now = Utc::now().to_rfc3339();
        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        if profiles.iter().any(|p| p.id == id) {
            return Err(NetworkError::InvalidInput(format!(
                "network profile '{id}' already exists"
            )));
        }

        let profile = self.build_profile(id, None, input, &now)?;
        let summary = redact_profile(&profile);
        profiles.push(profile);
        self.save_all_internal(&profiles).await?;
        Ok(summary)
    }

    /// Updates an existing profile, preserving stored secrets when omitted in the update input.
    pub async fn update_profile(
        &self,
        profile_id: &str,
        input: NetworkSourceProfileInput,
    ) -> NetworkResult<NetworkSourceProfileSummary> {
        let mut profiles = self.load_all_internal().await?;
        let Some(idx) = profiles.iter().position(|p| p.id == profile_id) else {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::NotFound,
                format!("network profile '{profile_id}' not found"),
            ));
        };

        let existing = profiles[idx].clone();
        let now = Utc::now().to_rfc3339();
        let updated = self.build_profile(profile_id.to_owned(), Some(&existing), input, &now)?;
        let summary = redact_profile(&updated);
        profiles[idx] = updated;
        self.save_all_internal(&profiles).await?;
        Ok(summary)
    }

    /// Deletes a profile by ID, returning `true` if a profile was removed.
    pub async fn delete_profile(&self, profile_id: &str) -> NetworkResult<bool> {
        let mut profiles = self.load_all_internal().await?;
        let before = profiles.len();
        profiles.retain(|p| p.id != profile_id);
        if profiles.len() == before {
            return Ok(false);
        }
        self.save_profiles(&profiles,true).await?;
        Ok(true)
    }

    /// Decrypts credentials stored on `profile` into a runtime `NetworkAuth`.
    pub fn resolve_auth(&self, profile: &NetworkSourceProfile) -> NetworkResult<NetworkAuth> {
        let scope = format!("{CREDENTIAL_SCOPE}:{}", profile.id);
        match profile.credential.kind {
            NetworkCredentialKind::Anonymous => Ok(NetworkAuth::Anonymous),
            NetworkCredentialKind::Password => {
                let username = profile.credential.username.clone().unwrap_or_default();
                let password = match &profile.credential.password_encrypted {
                    Some(env) => self.codec.unseal(&scope, env)?,
                    None => String::new(),
                };
                Ok(NetworkAuth::Password { username, password })
            }
            NetworkCredentialKind::PrivateKey => {
                let username = profile.credential.username.clone().unwrap_or_default();
                let private_key_path = profile
                    .credential
                    .private_key_path
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        NetworkError::source(
                            NetworkSourceErrorCode::InvalidProfile,
                            "privateKey authentication requires privateKeyPath",
                        )
                    })?;
                let passphrase = match &profile.credential.passphrase_encrypted {
                    Some(env) => Some(self.codec.unseal(&scope, env)?),
                    None => None,
                };
                Ok(NetworkAuth::PrivateKey {
                    username,
                    private_key_path,
                    passphrase,
                })
            }
        }
    }

    fn build_profile(
        &self,
        id: String,
        existing: Option<&NetworkSourceProfile>,
        input: NetworkSourceProfileInput,
        now: &str,
    ) -> NetworkResult<NetworkSourceProfile> {
        use crate::types::NetworkProtocol;

        let name = input.name.trim().to_owned();
        if name.is_empty() {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::InvalidProfile,
                "network profile name cannot be empty",
            ));
        }

        let host = input.host.trim().to_owned();
        if input.protocol != NetworkProtocol::Dlna && host.is_empty() {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::InvalidProfile,
                format!("{} profile requires host", input.protocol),
            ));
        }

        if input.protocol == NetworkProtocol::Smb
            && input
                .share_name
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
        {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::InvalidProfile,
                "SMB profile requires shareName",
            ));
        }
        if input.protocol == NetworkProtocol::Nfs
            && input
                .export_path
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
        {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::InvalidProfile,
                "NFS profile requires exportPath",
            ));
        }
        if input.protocol == NetworkProtocol::Dlna
            && input
                .device_url
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
            && host.is_empty()
        {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::InvalidProfile,
                "DLNA profile requires deviceUrl or host",
            ));
        }

        let base_path = match input.base_path.as_deref() {
            Some(raw) => normalize_remote_path(raw)?,
            None => "/".to_owned(),
        };

        let scope = format!("{CREDENTIAL_SCOPE}:{id}");
        let credential = self.build_credential_ref(&scope, existing, &input)?;

        let raw_bookmarks = input
            .bookmarks
            .or_else(|| existing.map(|p| p.bookmarks.clone()))
            .unwrap_or_default();
        if raw_bookmarks.len() > MAX_BOOKMARKS {
            return Err(NetworkError::LimitExceeded(format!(
                "bookmarks exceed limit of {MAX_BOOKMARKS}"
            )));
        }
        let mut bookmarks = Vec::with_capacity(raw_bookmarks.len());
        let mut seen_bookmarks = HashSet::new();
        for b in raw_bookmarks {
            let norm = normalize_remote_path(&b)?;
            if seen_bookmarks.insert(norm.clone()) {
                bookmarks.push(norm);
            }
        }

        let options = sanitize_options(input.options.unwrap_or_default());

        Ok(NetworkSourceProfile {
            id,
            name,
            protocol: input.protocol,
            host,
            port: input.port,
            base_path,
            share_name: clean_opt(input.share_name),
            export_path: clean_opt(input.export_path),
            device_url: clean_opt(input.device_url),
            webdav_scheme: input.webdav_scheme,
            options,
            bookmarks,
            credential,
            created_at: existing.map_or_else(|| now.to_owned(), |p| p.created_at.clone()),
            updated_at: now.to_owned(),
        })
    }

    fn build_credential_ref(
        &self,
        scope: &str,
        existing: Option<&NetworkSourceProfile>,
        input: &NetworkSourceProfileInput,
    ) -> NetworkResult<NetworkCredentialRef> {
        let username = clean_opt(input.username.clone());
        match input.credential_kind {
            NetworkCredentialKind::Anonymous => Ok(NetworkCredentialRef {
                kind: NetworkCredentialKind::Anonymous,
                username: None,
                has_password: false,
                private_key_path: None,
                has_passphrase: false,
                password_encrypted: None,
                passphrase_encrypted: None,
            }),
            NetworkCredentialKind::Password => {
                let password_encrypted = if let Some(plain) = input.password.as_deref() {
                    if plain.is_empty() {
                        None
                    } else {
                        Some(self.seal_bounded(scope, plain)?)
                    }
                } else {
                    existing
                        .filter(|p| p.credential.kind == NetworkCredentialKind::Password)
                        .and_then(|p| p.credential.password_encrypted.clone())
                };
                Ok(NetworkCredentialRef {
                    kind: NetworkCredentialKind::Password,
                    username,
                    has_password: password_encrypted.is_some(),
                    private_key_path: None,
                    has_passphrase: false,
                    password_encrypted,
                    passphrase_encrypted: None,
                })
            }
            NetworkCredentialKind::PrivateKey => {
                let key_path = clean_opt(input.private_key_path.clone()).ok_or_else(|| {
                    NetworkError::source(
                        NetworkSourceErrorCode::InvalidProfile,
                        "privateKey credential requires privateKeyPath",
                    )
                })?;
                let passphrase_encrypted = if let Some(plain) = input.passphrase.as_deref() {
                    if plain.is_empty() {
                        None
                    } else {
                        Some(self.seal_bounded(scope, plain)?)
                    }
                } else {
                    existing
                        .filter(|p| p.credential.kind == NetworkCredentialKind::PrivateKey)
                        .and_then(|p| p.credential.passphrase_encrypted.clone())
                };
                Ok(NetworkCredentialRef {
                    kind: NetworkCredentialKind::PrivateKey,
                    username,
                    has_password: false,
                    private_key_path: Some(key_path),
                    has_passphrase: passphrase_encrypted.is_some(),
                    password_encrypted: None,
                    passphrase_encrypted,
                })
            }
        }
    }

    fn seal_bounded(
        &self,
        scope: &str,
        plaintext: &str,
    ) -> NetworkResult<crate::vault::SecureValueEnvelope> {
        let env = self.codec.seal(scope, plaintext)?;
        let encoded = serde_json::to_vec(&env)?;
        if encoded.len() > MAX_ENCRYPTED_CREDENTIAL_BYTES {
            return Err(NetworkError::LimitExceeded(format!(
                "encrypted credential exceeds {MAX_ENCRYPTED_CREDENTIAL_BYTES} bytes"
            )));
        }
        Ok(env)
    }

    async fn load_all_internal(&self) -> NetworkResult<Vec<NetworkSourceProfile>> {
        let loaded: Option<ProfilesFile> = load_json_async(
            self.file_path.clone(),
            "network-profiles",
            MAX_NETWORK_PROFILES_FILE_BYTES,
        )
        .await?;
        Ok(loaded.map(|f| f.profiles).unwrap_or_default())
    }

    async fn save_all_internal(&self, profiles: &[NetworkSourceProfile]) -> NetworkResult<()> {
        self.save_profiles(profiles,false).await
    }
    async fn save_profiles(&self,profiles:&[NetworkSourceProfile],revoke:bool)->NetworkResult<()> {
        let payload = ProfilesFile {
            version: Some(1),
            profiles: profiles.to_vec(),
        };
        let value = serde_json::to_value(&payload)?;
        write_json_async(
            self.file_path.clone(),
            "network-profiles",
            MAX_NETWORK_PROFILES_FILE_BYTES,
            value,revoke,
        )
        .await
    }
}

fn clean_opt(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn sanitize_options(mut opts: NetworkSourceOptions) -> NetworkSourceOptions {
    opts.connect_timeout_ms = opts.connect_timeout_ms.clamp(1_000, 120_000);
    opts.transfer_timeout_ms = opts.transfer_timeout_ms.clamp(1_000, 3_600_000);
    opts.max_concurrent_transfers = opts.max_concurrent_transfers.clamp(1, 16);
    opts
}

/// Per-profile persisted library index (`roots` + scanned `entries`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetworkProfileLibrary {
    #[serde(default)]
    pub roots: Vec<String>,
    #[serde(default)]
    pub entries: Vec<NetworkEntry>,
}

/// Persistent manager for scanned `NetworkEntry` items stored in `library.json`.
#[derive(Clone)]
pub struct NetworkLibraryStore {
    file_path: PathBuf,
}

impl NetworkLibraryStore {
    /// Creates a library store backed by `file_path`.
    #[must_use]
    pub fn new(file_path: impl Into<PathBuf>) -> Self {
        Self {
            file_path: file_path.into(),
        }
    }

    /// Returns the path of `library.json`.
    #[must_use]
    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    /// Loads all indexed profile libraries keyed by `profile_id`.
    pub async fn load_all(&self) -> NetworkResult<BTreeMap<String, NetworkProfileLibrary>> {
        let value_opt: Option<Value> = load_json_async(
            self.file_path.clone(),
            "network-library",
            MAX_NETWORK_LIBRARY_BYTES,
        )
        .await?;
        let Some(value) = value_opt else {
            return Ok(BTreeMap::new());
        };
        if let Some(nested) = value.get("entriesByProfile") {
            return Ok(serde_json::from_value(nested.clone())?);
        }
        Ok(serde_json::from_value(value)?)
    }

    /// Replaces the subtree under `scan_root` for `profile_id` while retaining entries outside `scan_root`.
    pub async fn replace_scan_root(
        &self,
        profile_id: &str,
        scan_root: &str,
        discovered: Vec<NetworkEntry>,
    ) -> NetworkResult<Vec<NetworkEntry>> {
        let norm_root = normalize_remote_path(scan_root)?;
        let mut all = self.load_all().await?;
        let bucket = all.entry(profile_id.to_owned()).or_default();

        if !bucket.roots.iter().any(|r| r == &norm_root) {
            bucket.roots.push(norm_root.clone());
        }

        let mut kept: Vec<NetworkEntry> = bucket
            .entries
            .drain(..)
            .filter(|entry| !belongs_to_root(&entry.remote_path, &norm_root))
            .collect();

        let mut seen_ids: HashSet<String> = kept.iter().map(|e| e.id.clone()).collect();
        for entry in discovered {
            if seen_ids.insert(entry.id.clone()) {
                kept.push(entry);
            }
        }
        bucket.entries = kept.clone();
        self.save_all(&all).await?;
        Ok(kept)
    }

    /// Inserts or updates a batch of enriched entries within `profile_id`.
    pub async fn upsert_entries(
        &self,
        profile_id: &str,
        updates: &[NetworkEntry],
    ) -> NetworkResult<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let mut all = self.load_all().await?;
        let bucket = all.entry(profile_id.to_owned()).or_default();

        for update in updates {
            if let Some(slot) = bucket.entries.iter_mut().find(|e| e.id == update.id) {
                *slot = update.clone();
            } else {
                bucket.entries.push(update.clone());
            }
        }
        self.save_all(&all).await
    }

    /// Removes all indexed data associated with `profile_id`.
    pub async fn remove_profile(&self, profile_id: &str) -> NetworkResult<()> {
        let mut all = self.load_all().await?;
        if all.remove(profile_id).is_some() {
            self.save_index(&all,true).await?;
        }
        Ok(())
    }

    /// Remove a single entry from the local index, not from the remote filesystem.
    pub async fn remove_entry(&self, profile_id: &str, entry_id: &str) -> NetworkResult<bool> {
        let mut all = self.load_all().await?;
        let Some(lib) = all.get_mut(profile_id) else {
            return Ok(false);
        };
        let count = lib.entries.len();
        lib.entries.retain(|e| e.id != entry_id);
        if lib.entries.len() == count {
            return Ok(false);
        }
        self.save_all(&all).await?;
        Ok(true)
    }

    /// Queries audio entries across one or all profiles matching a case-insensitive substring.
    pub async fn search(
        &self,
        profile_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> NetworkResult<Vec<NetworkEntry>> {
        let needle = query.trim().to_ascii_lowercase();
        let all = self.load_all().await?;
        let mut matches = Vec::new();
        let cap = limit.clamp(1, 5000);

        for (pid, lib) in all {
            if profile_id.is_some_and(|want| want != pid) {
                continue;
            }
            for entry in lib.entries {
                if entry.kind != NetworkEntryKind::Audio {
                    continue;
                }
                if needle.is_empty() || entry_matches_query(&entry, &needle) {
                    matches.push(entry);
                    if matches.len() >= cap {
                        return Ok(matches);
                    }
                }
            }
        }
        Ok(matches)
    }

    async fn save_all(&self, all: &BTreeMap<String, NetworkProfileLibrary>) -> NetworkResult<()> {
        self.save_index(all,false).await
    }
    async fn save_index(&self,all:&BTreeMap<String,NetworkProfileLibrary>,revoke:bool)->NetworkResult<()> {
        let value = serde_json::to_value(all)?;
        let raw = serde_json::to_string(&value)?;
        let _: Value = parse_json_with_nesting_limit(&raw, "network-library")?;
        write_json_async(
            self.file_path.clone(),
            "network-library",
            MAX_NETWORK_LIBRARY_BYTES,
            value,revoke,
        )
        .await
    }
}

/// Returns `true` when `remote_path` equals `root` or lies beneath `root/`.
#[must_use]
pub fn belongs_to_root(remote_path: &str, root: &str) -> bool {
    let norm_entry = normalize_remote_path(remote_path).unwrap_or_else(|_| remote_path.to_owned());
    let norm_root = normalize_remote_path(root).unwrap_or_else(|_| root.to_owned());
    if norm_root == "/" {
        return true;
    }
    norm_entry == norm_root || norm_entry.starts_with(&format!("{norm_root}/"))
}

fn entry_matches_query(entry: &NetworkEntry, needle_lower: &str) -> bool {
    let in_str =
        |opt: Option<&str>| opt.is_some_and(|s| s.to_ascii_lowercase().contains(needle_lower));
    if entry.name.to_ascii_lowercase().contains(needle_lower)
        || entry
            .remote_path
            .to_ascii_lowercase()
            .contains(needle_lower)
    {
        return true;
    }
    let Some(meta) = entry.metadata.as_ref() else {
        return false;
    };
    in_str(meta.title.as_deref())
        || in_str(meta.artist.as_deref())
        || in_str(meta.album.as_deref())
        || in_str(meta.album_artist.as_deref())
        || meta.artists.as_ref().is_some_and(|list| {
            list.iter()
                .any(|a| a.to_ascii_lowercase().contains(needle_lower))
        })
}
