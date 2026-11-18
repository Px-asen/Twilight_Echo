//! `.tep` archive validation/extraction, atomic plugin state persistence, DPAPI / scrypt
//! encrypted secret storage, settings repository, and transactional staged updates.

use crate::error::{PluginError, Result};
use crate::experience::{PluginSettingField, PluginSettingFieldType};
use crate::manifest::validate_plugin_manifest;
use crate::types::{TwilightPluginManifest, TwilightPluginStateRecord};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use rand::RngCore;
use scrypt::{Params as ScryptParams, scrypt};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use zip::ZipArchive;

pub const MAX_PLUGIN_PACKAGE_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_PLUGIN_EXTRACTED_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_PLUGIN_PACKAGE_FILES: usize = 2_000;
pub const MAX_PLUGIN_ENTRY_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_PLUGIN_ENTRY_PATH_LENGTH: usize = 4_096;

/// Output returned after validating and extracting a `.tep` package.
#[derive(Debug, Clone)]
pub struct ExtractedTepPackage {
    pub package_root: PathBuf,
    pub manifest: TwilightPluginManifest,
    pub file_count: usize,
    pub extracted_bytes: u64,
}

/// Validates a ZIP entry path from a `.tep` package against path traversal, symlinks/drives, and oversized names.
pub fn validate_tep_entry_path(raw: &str) -> Result<Vec<String>> {
    if raw.is_empty() {
        return Err(PluginError::Security("empty ZIP entry path in .tep".into()));
    }
    if raw.len() > MAX_PLUGIN_ENTRY_PATH_LENGTH {
        return Err(PluginError::Security(format!(
            ".tep entry path exceeds max length {MAX_PLUGIN_ENTRY_PATH_LENGTH}"
        )));
    }
    if raw.contains('\0') {
        return Err(PluginError::Security(
            ".tep entry path contains NUL byte".into(),
        ));
    }
    if raw.contains('\\') {
        return Err(PluginError::Security(format!(
            ".tep entry path must not contain backslashes: {raw}"
        )));
    }
    if raw.starts_with('/') || raw.starts_with('~') {
        return Err(PluginError::Security(format!(
            ".tep entry path must be relative: {raw}"
        )));
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(PluginError::Security(format!(
            ".tep entry path must not specify a Windows drive: {raw}"
        )));
    }

    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let mut segments = Vec::new();
    for seg in trimmed.split('/') {
        match seg {
            "" | "." => {
                return Err(PluginError::Security(format!(
                    ".tep entry path contains empty or `.` segment: {raw}"
                )));
            }
            ".." => {
                return Err(PluginError::Security(format!(
                    ".tep entry path contains `..` traversal: {raw}"
                )));
            }
            other => segments.push(other.to_string()),
        }
    }
    Ok(segments)
}

/// Validates and extracts a `.tep` archive into `dest_dir` with strict bomb, symlink, and zip-slip guards.
pub fn extract_tep_package(tep_path: &Path, dest_dir: &Path) -> Result<ExtractedTepPackage> {
    let meta = fs::metadata(tep_path)?;
    if !meta.is_file() {
        return Err(PluginError::InvalidInput(format!(
            ".tep package is not a regular file: {}",
            tep_path.display()
        )));
    }
    if meta.len() > MAX_PLUGIN_PACKAGE_BYTES {
        return Err(PluginError::Security(format!(
            ".tep package exceeds max size {} bytes",
            MAX_PLUGIN_PACKAGE_BYTES
        )));
    }

    let file = File::open(tep_path)?;
    let mut archive = ZipArchive::new(file)?;
    if archive.len() > MAX_PLUGIN_PACKAGE_FILES {
        return Err(PluginError::Security(format!(
            ".tep package exceeds max entry count {MAX_PLUGIN_PACKAGE_FILES}"
        )));
    }

    if dest_dir.exists() {
        fs::remove_dir_all(dest_dir)?;
    }
    fs::create_dir_all(dest_dir)?;

    let mut total_extracted: u64 = 0;
    let mut file_count: usize = 0;
    let mut buf = vec![0u8; 32 * 1024];

    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx)?;
        let raw_name = entry.name().to_string();

        if entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|mode| (mode & 0o170000) == 0o120000)
        {
            return Err(PluginError::Security(format!(
                ".tep archive must not contain symlinks: {raw_name}"
            )));
        }

        if entry.size() > MAX_PLUGIN_ENTRY_BYTES {
            return Err(PluginError::Security(format!(
                ".tep entry {raw_name} declared size exceeds max {MAX_PLUGIN_ENTRY_BYTES} bytes"
            )));
        }

        let segments = validate_tep_entry_path(&raw_name)?;
        if segments.is_empty() {
            continue;
        }

        let mut target = dest_dir.to_path_buf();
        for seg in &segments {
            target.push(seg);
        }

        if !ensure_within_base(dest_dir, &target) {
            return Err(PluginError::Security(format!(
                ".tep entry escaped destination directory: {raw_name}"
            )));
        }

        if entry.is_dir() || raw_name.ends_with('/') {
            fs::create_dir_all(&target)?;
            continue;
        }

        file_count += 1;
        if file_count > MAX_PLUGIN_PACKAGE_FILES {
            return Err(PluginError::Security(format!(
                ".tep package exceeds max file count {MAX_PLUGIN_PACKAGE_FILES}"
            )));
        }

        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut out_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        let mut entry_written: u64 = 0;

        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            entry_written = entry_written.saturating_add(n as u64);
            total_extracted = total_extracted.saturating_add(n as u64);

            if entry_written > MAX_PLUGIN_ENTRY_BYTES {
                return Err(PluginError::Security(format!(
                    ".tep entry {raw_name} actual uncompressed size exceeds {MAX_PLUGIN_ENTRY_BYTES} bytes"
                )));
            }
            if total_extracted > MAX_PLUGIN_EXTRACTED_BYTES {
                return Err(PluginError::Security(format!(
                    ".tep archive uncompressed payload exceeds {MAX_PLUGIN_EXTRACTED_BYTES} bytes"
                )));
            }
            out_file.write_all(&buf[..n])?;
        }
        out_file.sync_all()?;
    }

    let package_root = locate_extracted_package_root(dest_dir)?;
    let manifest_raw = fs::read_to_string(package_root.join("plugin.json"))?;
    let manifest_val: Value = serde_json::from_str(&manifest_raw)?;
    let manifest = validate_plugin_manifest(&manifest_val)?;

    Ok(ExtractedTepPackage {
        package_root,
        manifest,
        file_count,
        extracted_bytes: total_extracted,
    })
}

fn ensure_within_base(base: &Path, candidate: &Path) -> bool {
    let mut base_parts: Vec<Component<'_>> = Vec::new();
    for comp in base.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                base_parts.pop();
            }
            other => base_parts.push(other),
        }
    }
    let mut cand_parts: Vec<Component<'_>> = Vec::new();
    for comp in candidate.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                cand_parts.pop();
            }
            other => cand_parts.push(other),
        }
    }
    cand_parts.len() > base_parts.len() && cand_parts[..base_parts.len()] == base_parts[..]
}

fn locate_extracted_package_root(dest_dir: &Path) -> Result<PathBuf> {
    let root_manifest = dest_dir.join("plugin.json");
    if root_manifest.is_file() {
        return Ok(dest_dir.to_path_buf());
    }

    let mut subdirs = Vec::new();
    for entry in fs::read_dir(dest_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == "__MACOSX" {
            continue;
        }
        if entry.path().is_dir() {
            subdirs.push(entry.path());
        } else {
            return Err(PluginError::InvalidInput(
                ".tep 压缩包根目录缺少 plugin.json".into(),
            ));
        }
    }

    if subdirs.len() == 1 && subdirs[0].join("plugin.json").is_file() {
        return Ok(subdirs.remove(0));
    }

    Err(PluginError::InvalidInput(
        ".tep 压缩包中未找到有效 plugin.json".into(),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SecureStorageBackend {
    WindowsDpapi,
    ElectronSafeStorage,
    Aes256GcmMachine,
}

/// Encrypted secret envelope stored on disk (`__twilightSecure: true`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecureValueEnvelope {
    #[serde(rename = "__twilightSecure")]
    pub twilight_secure: bool,
    pub version: u32,
    pub backend: SecureStorageBackend,
    pub ciphertext: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iv: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

/// Encrypts plaintext using native Windows DPAPI when running on Windows, or portable machine scrypt + AES-256-GCM elsewhere.
pub fn encrypt_secure_value(scope: &str, plaintext: &str) -> Result<SecureValueEnvelope> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(dpapi_cipher) = dpapi_protect(plaintext.as_bytes()) {
            return Ok(SecureValueEnvelope {
                twilight_secure: true,
                version: 1,
                backend: SecureStorageBackend::WindowsDpapi,
                ciphertext: B64.encode(dpapi_cipher),
                iv: None,
                tag: None,
            });
        }
    }
    encrypt_machine_aes256_gcm(scope, plaintext)
}

/// Decrypts a `SecureValueEnvelope` matching its recorded backend (`windows-dpapi` or `aes-256-gcm-machine`).
pub fn decrypt_secure_value(scope: &str, envelope: &SecureValueEnvelope) -> Result<String> {
    if !envelope.twilight_secure || envelope.version != 1 {
        return Err(PluginError::Security(
            "invalid secure value envelope header".into(),
        ));
    }
    match envelope.backend {
        SecureStorageBackend::WindowsDpapi => {
            #[cfg(target_os = "windows")]
            {
                let raw = B64
                    .decode(&envelope.ciphertext)
                    .map_err(|e| PluginError::Security(format!("invalid dpapi base64: {e}")))?;
                let pt = dpapi_unprotect(&raw)?;
                String::from_utf8(pt)
                    .map_err(|e| PluginError::Security(format!("non-UTF8 secret payload: {e}")))
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = scope;
                Err(PluginError::Security(
                    "windows-dpapi secret cannot be decrypted on non-Windows hosts".into(),
                ))
            }
        }
        SecureStorageBackend::Aes256GcmMachine => decrypt_machine_aes256_gcm(scope, envelope),
        SecureStorageBackend::ElectronSafeStorage => Err(PluginError::Security(
            "legacy electron-safe-storage ciphertext requires Electron safeStorage migration"
                .into(),
        )),
    }
}

/// Encrypts a secret using deterministic per-machine scrypt KDF + random 12-byte IV AES-256-GCM.
pub fn encrypt_machine_aes256_gcm(scope: &str, plaintext: &str) -> Result<SecureValueEnvelope> {
    let key = derive_machine_aes_key(scope)?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| PluginError::Security(format!("aes-256-gcm key init failed: {e}")))?;
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let combined = cipher
        .encrypt(Nonce::from_slice(&iv), Payload::from(plaintext.as_bytes()))
        .map_err(|e| PluginError::Security(format!("aes-256-gcm encrypt failed: {e}")))?;

    let split_at = combined.len().saturating_sub(16);
    let (ct, tag) = combined.split_at(split_at);
    Ok(SecureValueEnvelope {
        twilight_secure: true,
        version: 1,
        backend: SecureStorageBackend::Aes256GcmMachine,
        ciphertext: B64.encode(ct),
        iv: Some(B64.encode(iv)),
        tag: Some(B64.encode(tag)),
    })
}

/// Decrypts an `aes-256-gcm-machine` envelope.
pub fn decrypt_machine_aes256_gcm(scope: &str, envelope: &SecureValueEnvelope) -> Result<String> {
    let iv_b64 = envelope
        .iv
        .as_deref()
        .ok_or_else(|| PluginError::Security("missing iv in aes-256-gcm envelope".into()))?;
    let tag_b64 = envelope
        .tag
        .as_deref()
        .ok_or_else(|| PluginError::Security("missing tag in aes-256-gcm envelope".into()))?;
    let iv = B64
        .decode(iv_b64)
        .map_err(|e| PluginError::Security(format!("invalid aes iv base64: {e}")))?;
    if iv.len() != 12 {
        return Err(PluginError::Security(
            "aes-256-gcm iv must be 12 bytes".into(),
        ));
    }
    let ct = B64
        .decode(&envelope.ciphertext)
        .map_err(|e| PluginError::Security(format!("invalid aes ciphertext base64: {e}")))?;
    let tag = B64
        .decode(tag_b64)
        .map_err(|e| PluginError::Security(format!("invalid aes tag base64: {e}")))?;
    if tag.len() != 16 {
        return Err(PluginError::Security(
            "aes-256-gcm tag must be 16 bytes".into(),
        ));
    }

    let mut combined = Vec::with_capacity(ct.len() + tag.len());
    combined.extend_from_slice(&ct);
    combined.extend_from_slice(&tag);

    let key = derive_machine_aes_key(scope)?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| PluginError::Security(format!("aes-256-gcm key init failed: {e}")))?;
    let plaintext = cipher
        .decrypt(Nonce::from_slice(&iv), Payload::from(combined.as_slice()))
        .map_err(|_| PluginError::Security("aes-256-gcm authentication failed".into()))?;
    String::from_utf8(plaintext)
        .map_err(|e| PluginError::Security(format!("decrypted payload is not valid UTF-8: {e}")))
}

fn derive_machine_aes_key(scope: &str) -> Result<[u8; 32]> {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unknown-host".into());
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "unknown-user".into());
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| "unknown-home".into());
    let material = [
        "twilight-echo-secure-storage-v1",
        std::env::consts::OS,
        std::env::consts::ARCH,
        host.as_str(),
        user.as_str(),
        home.as_str(),
        scope,
    ]
    .join("\0");

    let params = ScryptParams::new(14, 8, 1, 32)
        .map_err(|e| PluginError::Security(format!("scrypt params failed: {e}")))?;
    let mut key = [0u8; 32];
    scrypt(
        material.as_bytes(),
        b"twilight-echo-local-machine",
        &params,
        &mut key,
    )
    .map_err(|e| PluginError::Security(format!("scrypt derivation failed: {e}")))?;
    Ok(key)
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };

    let mut in_buf = plaintext.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: in_buf.len() as u32,
        pbData: if in_buf.is_empty() {
            std::ptr::null_mut()
        } else {
            in_buf.as_mut_ptr()
        },
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    let res = unsafe {
        CryptProtectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if let Err(e) = res {
        return Err(PluginError::Security(format!(
            "CryptProtectData failed: {e}"
        )));
    }
    let out_bytes = unsafe {
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let vec = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData.cast())));
        vec
    };
    Ok(out_bytes)
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let mut in_buf = ciphertext.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: in_buf.len() as u32,
        pbData: if in_buf.is_empty() {
            std::ptr::null_mut()
        } else {
            in_buf.as_mut_ptr()
        },
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    let res = unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if let Err(e) = res {
        return Err(PluginError::Security(format!(
            "CryptUnprotectData failed: {e}"
        )));
    }
    let out_bytes = unsafe {
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let vec = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData.cast())));
        vec
    };
    Ok(out_bytes)
}

/// Persisted plugin state map serialized atomically with `.bak` backup and `.corrupt` quarantine.
#[derive(Debug, Clone)]
pub struct PluginStatePersistence {
    state_path: PathBuf,
    backup_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedStateEnvelope {
    version: u32,
    plugins: BTreeMap<String, TwilightPluginStateRecord>,
}

impl PluginStatePersistence {
    pub fn new(state_path: impl Into<PathBuf>) -> Self {
        let state_path = state_path.into();
        let mut backup_os = state_path.as_os_str().to_os_string();
        backup_os.push(".bak");
        Self {
            state_path,
            backup_path: PathBuf::from(backup_os),
        }
    }

    pub fn load(&self) -> Result<BTreeMap<String, TwilightPluginStateRecord>> {
        if self.state_path.exists() {
            match self.try_read_state_file(&self.state_path) {
                Ok(map) => return Ok(map),
                Err(_) => {
                    self.quarantine_corrupt_file(&self.state_path);
                    if self.backup_path.exists()
                        && let Ok(map) = self.try_read_state_file(&self.backup_path)
                    {
                        let _ = self.save(&map);
                        return Ok(map);
                    }
                    return Ok(BTreeMap::new());
                }
            }
        }
        if self.backup_path.exists()
            && let Ok(map) = self.try_read_state_file(&self.backup_path)
        {
            return Ok(map);
        }
        Ok(BTreeMap::new())
    }

    pub fn save(&self, states: &BTreeMap<String, TwilightPluginStateRecord>) -> Result<()> {
        if let Some(parent) = self.state_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let payload = serde_json::to_string_pretty(&PersistedStateEnvelope {
            version: 1,
            plugins: states.clone(),
        })?;

        if self.state_path.exists() {
            let _ = fs::copy(&self.state_path, &self.backup_path);
        }
        atomic_write_text(&self.state_path, &payload)
    }

    fn try_read_state_file(
        &self,
        path: &Path,
    ) -> Result<BTreeMap<String, TwilightPluginStateRecord>> {
        let text = fs::read_to_string(path)?;
        if text.trim().is_empty() {
            return Err(PluginError::InvalidInput("empty state file".into()));
        }
        let val: Value = serde_json::from_str(&text)?;
        if let Some(obj) = val.as_object()
            && let Some(plugins_val) = obj.get("plugins")
        {
            let map: BTreeMap<String, TwilightPluginStateRecord> =
                serde_json::from_value(plugins_val.clone())?;
            return Ok(map);
        }
        let map: BTreeMap<String, TwilightPluginStateRecord> = serde_json::from_value(val)?;
        Ok(map)
    }

    fn quarantine_corrupt_file(&self, path: &Path) {
        let ts = chrono::Utc::now().timestamp_millis();
        let mut corrupt_os = path.as_os_str().to_os_string();
        corrupt_os.push(format!(".corrupt-{ts}"));
        let _ = fs::rename(path, PathBuf::from(corrupt_os));
    }
}

pub fn atomic_write_text(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        "{}.tmp-{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("plugin"),
        uuid::Uuid::new_v4()
    );
    let tmp_path = path.with_file_name(tmp_name);
    {
        let mut f = File::create(&tmp_path)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
    }
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Stores plugin configuration values cleanly, automatically routing secret keys through `SecureValueEnvelope`.
#[derive(Debug, Clone)]
pub struct PluginSettingsRepository {
    base_dir: PathBuf,
}

impl PluginSettingsRepository {
    pub fn new(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: base_dir.into(),
        }
    }

    fn settings_file(&self, plugin_id: &str) -> PathBuf {
        self.base_dir
            .join(sanitize_id(plugin_id))
            .join("settings.json")
    }

    fn secrets_file(&self, plugin_id: &str) -> PathBuf {
        self.base_dir
            .join(sanitize_id(plugin_id))
            .join("secrets.json")
    }

    fn scope_for(plugin_id: &str, key: &str) -> String {
        format!("plugin:{plugin_id}:setting:{key}")
    }

    pub fn get_all(&self, plugin_id: &str) -> Result<Map<String, Value>> {
        let mut merged = self.read_plain_map(plugin_id)?;
        let secrets = self.read_secrets_map(plugin_id)?;
        for (key, env) in secrets {
            let scope = Self::scope_for(plugin_id, &key);
            if let Ok(plain) = decrypt_secure_value(&scope, &env) {
                merged.insert(key, Value::String(plain));
            }
        }
        Ok(merged)
    }

    pub fn get(&self, plugin_id: &str, key: &str) -> Result<Option<Value>> {
        let secrets = self.read_secrets_map(plugin_id)?;
        if let Some(env) = secrets.get(key) {
            let scope = Self::scope_for(plugin_id, key);
            let plain = decrypt_secure_value(&scope, env)?;
            return Ok(Some(Value::String(plain)));
        }
        let plain = self.read_plain_map(plugin_id)?;
        Ok(plain.get(key).cloned())
    }

    pub fn set(&self, plugin_id: &str, key: &str, value: Value, is_secret: bool) -> Result<()> {
        if is_secret {
            let s = value.as_str().ok_or_else(|| {
                PluginError::InvalidInput(format!("secret setting `{key}` must be a string"))
            })?;
            let scope = Self::scope_for(plugin_id, key);
            let env = encrypt_secure_value(&scope, s)?;
            let mut secrets = self.read_secrets_map(plugin_id)?;
            secrets.insert(key.to_string(), env);
            self.write_secrets_map(plugin_id, &secrets)?;

            let mut plain = self.read_plain_map(plugin_id)?;
            if plain.remove(key).is_some() {
                self.write_plain_map(plugin_id, &plain)?;
            }
            return Ok(());
        }

        let mut plain = self.read_plain_map(plugin_id)?;
        if value.is_null() {
            plain.remove(key);
        } else {
            plain.insert(key.to_string(), value);
        }
        self.write_plain_map(plugin_id, &plain)?;

        let mut secrets = self.read_secrets_map(plugin_id)?;
        if secrets.remove(key).is_some() {
            self.write_secrets_map(plugin_id, &secrets)?;
        }
        Ok(())
    }

    /// Saves a batch of settings according to the plugin's declared `PluginSettingField` schema.
    pub fn set_many_with_schema(
        &self,
        plugin_id: &str,
        schema: &[PluginSettingField],
        values: &Map<String, Value>,
    ) -> Result<()> {
        let secret_keys: std::collections::BTreeSet<&str> = schema
            .iter()
            .filter(|f| f.field_type == PluginSettingFieldType::Secret)
            .map(|f| f.key.as_str())
            .collect();

        for (k, v) in values {
            self.set(plugin_id, k, v.clone(), secret_keys.contains(k.as_str()))?;
        }
        Ok(())
    }

    /// Returns settings suitable for UI rendering where secret values are replaced by presence indicators.
    pub fn export_redacted(&self, plugin_id: &str) -> Result<Map<String, Value>> {
        let mut out = self.read_plain_map(plugin_id)?;
        let secrets = self.read_secrets_map(plugin_id)?;
        for (k, _) in secrets {
            out.insert(k, Value::String("[REDACTED]".into()));
        }
        Ok(out)
    }

    pub fn delete(&self, plugin_id: &str, key: &str) -> Result<()> {
        let mut plain = self.read_plain_map(plugin_id)?;
        if plain.remove(key).is_some() {
            self.write_plain_map(plugin_id, &plain)?;
        }
        let mut secrets = self.read_secrets_map(plugin_id)?;
        if secrets.remove(key).is_some() {
            self.write_secrets_map(plugin_id, &secrets)?;
        }
        Ok(())
    }

    pub fn delete_all_for_plugin(&self, plugin_id: &str) -> Result<()> {
        let dir = self.base_dir.join(sanitize_id(plugin_id));
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    fn read_plain_map(&self, plugin_id: &str) -> Result<Map<String, Value>> {
        let path = self.settings_file(plugin_id);
        if !path.exists() {
            return Ok(Map::new());
        }
        let text = fs::read_to_string(path)?;
        let parsed: Map<String, Value> = serde_json::from_str(&text)?;
        Ok(parsed)
    }

    fn write_plain_map(&self, plugin_id: &str, map: &Map<String, Value>) -> Result<()> {
        let path = self.settings_file(plugin_id);
        atomic_write_text(&path, &serde_json::to_string_pretty(map)?)
    }

    fn read_secrets_map(&self, plugin_id: &str) -> Result<BTreeMap<String, SecureValueEnvelope>> {
        let path = self.secrets_file(plugin_id);
        if !path.exists() {
            return Ok(BTreeMap::new());
        }
        let text = fs::read_to_string(path)?;
        let parsed: BTreeMap<String, SecureValueEnvelope> = serde_json::from_str(&text)?;
        Ok(parsed)
    }

    fn write_secrets_map(
        &self,
        plugin_id: &str,
        map: &BTreeMap<String, SecureValueEnvelope>,
    ) -> Result<()> {
        let path = self.secrets_file(plugin_id);
        atomic_write_text(&path, &serde_json::to_string_pretty(map)?)
    }
}

fn sanitize_id(plugin_id: &str) -> String {
    plugin_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Active directory swap handle allowing deterministic rollback if activation or verification fails.
#[derive(Debug)]
pub struct StagedPluginSwap {
    target_dir: PathBuf,
    backup_dir: Option<PathBuf>,
    committed: bool,
}

impl StagedPluginSwap {
    /// Atomically replaces `target_dir` with `staged_dir`, retaining a backup for rollback until `finalize()`.
    pub fn commit(staged_dir: &Path, target_dir: &Path) -> Result<Self> {
        if !staged_dir.is_dir() {
            return Err(PluginError::InvalidInput(format!(
                "staged plugin directory missing: {}",
                staged_dir.display()
            )));
        }
        if let Some(parent) = target_dir.parent() {
            fs::create_dir_all(parent)?;
        }
        let backup_dir = if target_dir.exists() {
            let mut os = target_dir.as_os_str().to_os_string();
            os.push(format!(".rollback-{}", uuid::Uuid::new_v4()));
            let bk = PathBuf::from(os);
            fs::rename(target_dir, &bk)?;
            Some(bk)
        } else {
            None
        };

        if let Err(err) = fs::rename(staged_dir, target_dir) {
            if let Some(bk) = &backup_dir {
                let _ = fs::rename(bk, target_dir);
            }
            return Err(PluginError::Io(err));
        }

        Ok(Self {
            target_dir: target_dir.to_path_buf(),
            backup_dir,
            committed: false,
        })
    }

    pub fn finalize(mut self) -> Result<()> {
        self.committed = true;
        if let Some(bk) = self.backup_dir.take()
            && bk.exists()
        {
            fs::remove_dir_all(bk)?;
        }
        Ok(())
    }

    pub fn rollback(mut self) -> Result<()> {
        self.committed = true;
        if self.target_dir.exists() {
            fs::remove_dir_all(&self.target_dir)?;
        }
        if let Some(bk) = self.backup_dir.take()
            && bk.exists()
        {
            fs::rename(bk, &self.target_dir)?;
        }
        Ok(())
    }
}

/// Runs a trial activation closure against a staged plugin update and rolls back atomically on error.
pub fn trial_staged_plugin_candidate<T, F>(
    staged_dir: &Path,
    target_dir: &Path,
    activate_candidate: F,
) -> Result<T>
where
    F: FnOnce(&Path) -> Result<T>,
{
    let swap = StagedPluginSwap::commit(staged_dir, target_dir)?;
    match activate_candidate(target_dir) {
        Ok(val) => {
            swap.finalize()?;
            Ok(val)
        }
        Err(err) => {
            let _ = swap.rollback();
            Err(err)
        }
    }
}
