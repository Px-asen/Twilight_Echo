//! Secure credential envelope vault compatible with legacy Electron vaults
//! (`electron-safe-storage` / Windows DPAPI and `aes-256-gcm-machine` scrypt fallback).

use std::sync::{LazyLock, Mutex};

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use regex::Regex;
use scrypt::{Params, scrypt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{NetworkError, NetworkResult};

const MACHINE_KEY_VERSION: &str = "twilight-echo-secure-storage-v1";
const MACHINE_KEY_SALT: &[u8] = b"twilight-echo-local-machine";
const AES_GCM_IV_LEN: usize = 12;
const AES_GCM_TAG_LEN: usize = 16;

static SENSITIVE_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:password|passphrase|secret|token|cookie|api[-_]?key|private[-_]?key|credential|auth)")
        .expect("sensitive key regex compiles")
});

/// Encryption backend identifier stored inside `SecureValueEnvelope`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SecureStorageBackend {
    #[serde(rename = "electron-safe-storage")]
    ElectronSafeStorage,
    #[serde(rename = "windows-dpapi")]
    WindowsDpapi,
    #[serde(rename = "aes-256-gcm-machine")]
    Aes256GcmMachine,
    #[serde(rename = "aes-256-gcm-profile")]
    Aes256GcmProfile,
}

/// Encrypted secret envelope matching `src/shared/secureValue.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecureValueEnvelope {
    #[serde(rename = "__twilightSecure")]
    pub twilight_secure: bool,
    pub version: u8,
    pub backend: SecureStorageBackend,
    pub ciphertext: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iv: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

/// Returns `true` if `key` names a sensitive credential field that must be redacted or sealed.
#[must_use]
pub fn is_sensitive_storage_key(key: &str) -> bool {
    SENSITIVE_KEY_RE.is_match(key)
}

/// Machine identity components matching Node's `deriveFallbackKey` in `secureStorage.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineKeyIdentity {
    pub platform: String,
    pub arch: String,
    pub hostname: String,
    pub username: String,
    pub homedir: String,
}

impl MachineKeyIdentity {
    /// Reads the host machine's identity components using Node-compatible OS/arch labels.
    #[must_use]
    pub fn current() -> Self {
        let platform = match std::env::consts::OS {
            "windows" => "win32",
            "macos" => "darwin",
            other => other,
        }
        .to_owned();

        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            "x86" => "ia32",
            other => other,
        }
        .to_owned();

        let hostname = read_machine_hostname();
        let username = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "unknown".to_owned());
        let homedir = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_default();

        Self {
            platform,
            arch,
            hostname,
            username,
            homedir,
        }
    }

    /// Derives the 32-byte AES-256 key for `scope` via Node-compatible `scryptSync` parameters
    /// (`N = 16384`, `r = 8`, `p = 1`, `dkLen = 32`).
    pub fn derive_key(&self, scope: &str) -> NetworkResult<[u8; 32]> {
        let material = format!(
            "{MACHINE_KEY_VERSION}\0{}\0{}\0{}\0{}\0{}\0{scope}",
            self.platform, self.arch, self.hostname, self.username, self.homedir
        );
        let params = Params::new(14, 8, 1, 32)
            .map_err(|err| NetworkError::Crypto(format!("invalid scrypt parameters: {err}")))?;
        let mut key = [0u8; 32];
        scrypt(material.as_bytes(), MACHINE_KEY_SALT, &params, &mut key)
            .map_err(|err| NetworkError::Crypto(format!("scrypt key derivation failed: {err}")))?;
        Ok(key)
    }

    /// Derives a profile-scoped 32-byte AES-256 key from machine identity + profile salt.
    pub fn derive_profile_key(&self, scope: &str, profile_id: &str) -> NetworkResult<[u8; 32]> {
        let machine = self.derive_key(scope)?;
        let mut hasher = Sha256::new();
        hasher.update(machine);
        hasher.update([0]);
        hasher.update(profile_id.as_bytes());
        Ok(hasher.finalize().into())
    }
}

#[cfg(windows)]
fn read_machine_hostname() -> String {
    use windows::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
    use windows::core::PWSTR;

    let mut len = 0u32;
    let _ = unsafe { GetComputerNameExW(ComputerNameDnsHostname, None, &mut len) };
    if len > 0 {
        let mut buf = vec![0u16; len as usize];
        if unsafe {
            GetComputerNameExW(
                ComputerNameDnsHostname,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
            )
        }
        .is_ok()
        {
            let trimmed = String::from_utf16_lossy(&buf[..len as usize]);
            if !trimmed.trim().is_empty() {
                return trimmed;
            }
        }
    }
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "localhost".to_owned())
}

#[cfg(not(windows))]
fn read_machine_hostname() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "localhost".to_owned())
}

/// Abstracts secret sealing/unsealing for production vaults and deterministic tests.
pub trait CredentialCodec: Send + Sync {
    /// Encrypts `plaintext` into a `SecureValueEnvelope` bound to `scope`.
    fn seal(&self, scope: &str, plaintext: &str) -> NetworkResult<SecureValueEnvelope>;

    /// Decrypts a previously sealed `SecureValueEnvelope` bound to `scope`.
    fn unseal(&self, scope: &str, envelope: &SecureValueEnvelope) -> NetworkResult<String>;
}

/// Native vault codec supporting Windows DPAPI and legacy Electron/Node `scrypt` AES-256-GCM.
#[derive(Debug, Clone)]
pub struct DefaultVaultCodec {
    identity: MachineKeyIdentity,
    prefer_dpapi: bool,
    electron_master_key: Option<Vec<u8>>,
}

impl Default for DefaultVaultCodec {
    fn default() -> Self {
        Self::new(MachineKeyIdentity::current())
    }
}

impl DefaultVaultCodec {
    /// Creates a codec using DPAPI when running on Windows and machine-scrypt elsewhere.
    #[must_use]
    pub fn new(identity: MachineKeyIdentity) -> Self {
        Self {
            identity,
            prefer_dpapi: cfg!(windows),
            electron_master_key: None,
        }
    }

    /// Creates a codec that always encrypts with Node-compatible `aes-256-gcm-machine`.
    #[must_use]
    pub fn machine_scrypt(identity: MachineKeyIdentity) -> Self {
        Self {
            identity,
            prefer_dpapi: false,
            electron_master_key: None,
        }
    }

    /// Supplies an already-decrypted 32-byte Chromium `os_crypt` master key (from `Local State`)
    /// so `v10`-prefixed Electron `safeStorage` envelopes can be decrypted cleanly on Windows.
    #[must_use]
    pub fn with_electron_master_key(mut self, key: Vec<u8>) -> Self {
        self.electron_master_key = Some(key);
        self
    }

    fn unseal_aes_gcm(
        &self,
        key: &[u8; 32],
        envelope: &SecureValueEnvelope,
    ) -> NetworkResult<String> {
        let iv_b64 = envelope
            .iv
            .as_deref()
            .ok_or_else(|| NetworkError::Crypto("AES-GCM envelope missing iv".to_owned()))?;
        let tag_b64 = envelope
            .tag
            .as_deref()
            .ok_or_else(|| NetworkError::Crypto("AES-GCM envelope missing tag".to_owned()))?;

        let iv_bytes = BASE64
            .decode(iv_b64)
            .map_err(|err| NetworkError::Crypto(format!("invalid base64 iv: {err}")))?;
        let tag_bytes = BASE64
            .decode(tag_b64)
            .map_err(|err| NetworkError::Crypto(format!("invalid base64 tag: {err}")))?;
        let cipher_bytes = BASE64
            .decode(&envelope.ciphertext)
            .map_err(|err| NetworkError::Crypto(format!("invalid base64 ciphertext: {err}")))?;

        let iv_arr: [u8; AES_GCM_IV_LEN] = iv_bytes.try_into().map_err(|_| {
            NetworkError::Crypto(format!(
                "invalid AES-GCM iv length (expected {AES_GCM_IV_LEN})"
            ))
        })?;
        if tag_bytes.len() != AES_GCM_TAG_LEN {
            return Err(NetworkError::Crypto(format!(
                "invalid AES-GCM tag length {} (expected {AES_GCM_TAG_LEN})",
                tag_bytes.len()
            )));
        }

        let mut combined = Vec::with_capacity(cipher_bytes.len() + tag_bytes.len());
        combined.extend_from_slice(&cipher_bytes);
        combined.extend_from_slice(&tag_bytes);

        let nonce = Nonce::from(iv_arr);
        let cipher = Aes256Gcm::new(key.into());
        let plaintext = cipher
            .decrypt(&nonce, combined.as_slice())
            .map_err(|_| NetworkError::Crypto("AES-GCM authentication failed".to_owned()))?;
        String::from_utf8(plaintext)
            .map_err(|err| NetworkError::Crypto(format!("decrypted secret is not UTF-8: {err}")))
    }

    fn seal_machine_aes_gcm(
        &self,
        scope: &str,
        plaintext: &str,
    ) -> NetworkResult<SecureValueEnvelope> {
        let key = self.identity.derive_key(scope)?;
        let mut iv = [0u8; AES_GCM_IV_LEN];
        getrandom::fill(&mut iv)
            .map_err(|err| NetworkError::Crypto(format!("CSPRNG failed: {err}")))?;

        let cipher = Aes256Gcm::new((&key).into());
        let nonce = Nonce::from(iv);
        let mut sealed = cipher
            .encrypt(&nonce, plaintext.as_bytes())
            .map_err(|_| NetworkError::Crypto("AES-GCM encryption failed".to_owned()))?;
        if sealed.len() < AES_GCM_TAG_LEN {
            return Err(NetworkError::Crypto(
                "AES-GCM output shorter than auth tag".to_owned(),
            ));
        }
        let split_at = sealed.len() - AES_GCM_TAG_LEN;
        let tag = sealed.split_off(split_at);

        Ok(SecureValueEnvelope {
            twilight_secure: true,
            version: 1,
            backend: SecureStorageBackend::Aes256GcmMachine,
            ciphertext: BASE64.encode(&sealed),
            iv: Some(BASE64.encode(iv)),
            tag: Some(BASE64.encode(tag)),
        })
    }
}

impl CredentialCodec for DefaultVaultCodec {
    fn seal(&self, scope: &str, plaintext: &str) -> NetworkResult<SecureValueEnvelope> {
        #[cfg(windows)]
        if self.prefer_dpapi {
            let protected = dpapi_protect(plaintext.as_bytes(), Some(scope.as_bytes()))?;
            return Ok(SecureValueEnvelope {
                twilight_secure: true,
                version: 1,
                backend: SecureStorageBackend::WindowsDpapi,
                ciphertext: BASE64.encode(protected),
                iv: None,
                tag: None,
            });
        }
        self.seal_machine_aes_gcm(scope, plaintext)
    }

    fn unseal(&self, scope: &str, envelope: &SecureValueEnvelope) -> NetworkResult<String> {
        validate_envelope_header(envelope)?;
        match envelope.backend {
            SecureStorageBackend::Aes256GcmMachine => {
                let key = self.identity.derive_key(scope)?;
                self.unseal_aes_gcm(&key, envelope)
            }
            SecureStorageBackend::Aes256GcmProfile => {
                let key = self.identity.derive_profile_key(scope, scope)?;
                self.unseal_aes_gcm(&key, envelope)
            }
            SecureStorageBackend::WindowsDpapi => {
                #[cfg(windows)]
                {
                    let raw = BASE64.decode(&envelope.ciphertext).map_err(|err| {
                        NetworkError::Crypto(format!("invalid base64 DPAPI payload: {err}"))
                    })?;
                    let plaintext = dpapi_unprotect(&raw, Some(scope.as_bytes()))
                        .or_else(|_| dpapi_unprotect(&raw, None))?;
                    String::from_utf8(plaintext).map_err(|err| {
                        NetworkError::Crypto(format!("decrypted secret is not UTF-8: {err}"))
                    })
                }
                #[cfg(not(windows))]
                {
                    Err(NetworkError::Crypto(
                        "windows-dpapi backend is only available on Windows".to_owned(),
                    ))
                }
            }
            SecureStorageBackend::ElectronSafeStorage => {
                let raw = BASE64.decode(&envelope.ciphertext).map_err(|err| {
                    NetworkError::Crypto(format!(
                        "invalid base64 electron-safe-storage payload: {err}"
                    ))
                })?;
                if raw.starts_with(b"v10")
                    && let Some(master_key) = self.electron_master_key.as_deref()
                    && master_key.len() == 32
                    && raw.len() > 3 + AES_GCM_IV_LEN + AES_GCM_TAG_LEN
                {
                    let iv_arr: [u8; AES_GCM_IV_LEN] =
                        raw[3..3 + AES_GCM_IV_LEN].try_into().map_err(|_| {
                            NetworkError::Crypto("invalid Electron v10 nonce".to_owned())
                        })?;
                    let nonce = Nonce::from(iv_arr);
                    let cipher = Aes256Gcm::new_from_slice(master_key).map_err(|_| {
                        NetworkError::Crypto("invalid Electron master key length".to_owned())
                    })?;
                    let plaintext =
                        cipher
                            .decrypt(&nonce, &raw[3 + AES_GCM_IV_LEN..])
                            .map_err(|_| {
                                NetworkError::Crypto(
                                    "failed to decrypt Electron v10 safeStorage blob".to_owned(),
                                )
                            })?;
                    return String::from_utf8(plaintext).map_err(|err| {
                        NetworkError::Crypto(format!("decrypted secret is not UTF-8: {err}"))
                    });
                }

                #[cfg(windows)]
                {
                    let plaintext = dpapi_unprotect(&raw, None)
                        .or_else(|_| dpapi_unprotect(&raw, Some(scope.as_bytes())))?;
                    String::from_utf8(plaintext).map_err(|err| {
                        NetworkError::Crypto(format!("decrypted secret is not UTF-8: {err}"))
                    })
                }
                #[cfg(not(windows))]
                {
                    Err(NetworkError::Crypto(
                        "electron-safe-storage requires Windows DPAPI or an Electron master key"
                            .to_owned(),
                    ))
                }
            }
        }
    }
}

fn validate_envelope_header(envelope: &SecureValueEnvelope) -> NetworkResult<()> {
    if !envelope.twilight_secure {
        return Err(NetworkError::Crypto(
            "invalid SecureValueEnvelope marker".to_owned(),
        ));
    }
    if envelope.version != 1 {
        return Err(NetworkError::Crypto(format!(
            "unsupported SecureValueEnvelope version {}",
            envelope.version
        )));
    }
    Ok(())
}

/// Deterministic in-memory codec useful in headless tests that do not depend on host DPAPI.
#[derive(Debug, Default)]
pub struct InMemoryVaultCodec {
    entries: Mutex<Vec<String>>,
}

impl CredentialCodec for InMemoryVaultCodec {
    fn seal(&self, _scope: &str, plaintext: &str) -> NetworkResult<SecureValueEnvelope> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| NetworkError::Crypto("vault mutex poisoned".to_owned()))?;
        let idx = guard.len();
        guard.push(plaintext.to_owned());
        Ok(SecureValueEnvelope {
            twilight_secure: true,
            version: 1,
            backend: SecureStorageBackend::Aes256GcmMachine,
            ciphertext: BASE64.encode(idx.to_string()),
            iv: None,
            tag: None,
        })
    }

    fn unseal(&self, _scope: &str, envelope: &SecureValueEnvelope) -> NetworkResult<String> {
        validate_envelope_header(envelope)?;
        let raw = BASE64
            .decode(&envelope.ciphertext)
            .map_err(|err| NetworkError::Crypto(err.to_string()))?;
        let idx_str =
            String::from_utf8(raw).map_err(|err| NetworkError::Crypto(err.to_string()))?;
        let idx: usize = idx_str
            .parse()
            .map_err(|_| NetworkError::Crypto("invalid in-memory vault index".to_owned()))?;
        let guard = self
            .entries
            .lock()
            .map_err(|_| NetworkError::Crypto("vault mutex poisoned".to_owned()))?;
        guard
            .get(idx)
            .cloned()
            .ok_or_else(|| NetworkError::Crypto("missing in-memory vault secret".to_owned()))
    }
}

#[cfg(windows)]
struct LocalMemGuard(*mut u8);

#[cfg(windows)]
impl Drop for LocalMemGuard {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        if !self.0.is_null() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.cast())));
            }
        }
    }
}

#[cfg(windows)]
/// Protects sensitive bytes with Windows DPAPI (`CRYPTPROTECT_UI_FORBIDDEN`).
pub fn dpapi_protect(plaintext: &[u8], entropy: Option<&[u8]>) -> NetworkResult<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };
    use windows::core::PCWSTR;

    let mut in_copy = plaintext.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(in_copy.len())
            .map_err(|_| NetworkError::LimitExceeded("DPAPI input exceeds u32".to_owned()))?,
        pbData: in_copy.as_mut_ptr(),
    };
    let mut entropy_copy = entropy.map(|bytes| bytes.to_vec());
    let entropy_blob = entropy_copy.as_mut().map(|buf| CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(buf.len()).unwrap_or(u32::MAX),
        pbData: buf.as_mut_ptr(),
    });
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            entropy_blob.as_ref().map(|b| std::ptr::from_ref(b)),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    }
    .map_err(|err| NetworkError::Crypto(format!("CryptProtectData failed: {err}")))?;

    let _guard = LocalMemGuard(out_blob.pbData);
    let len = out_blob.cbData as usize;
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, len) };
    Ok(slice.to_vec())
}

#[cfg(windows)]
/// Decrypts bytes previously protected via Windows DPAPI (`CRYPTPROTECT_UI_FORBIDDEN`).
pub fn dpapi_unprotect(ciphertext: &[u8], entropy: Option<&[u8]>) -> NetworkResult<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let mut in_copy = ciphertext.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(in_copy.len())
            .map_err(|_| NetworkError::LimitExceeded("DPAPI input exceeds u32".to_owned()))?,
        pbData: in_copy.as_mut_ptr(),
    };
    let mut entropy_copy = entropy.map(|bytes| bytes.to_vec());
    let entropy_blob = entropy_copy.as_mut().map(|buf| CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(buf.len()).unwrap_or(u32::MAX),
        pbData: buf.as_mut_ptr(),
    });
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            entropy_blob.as_ref().map(|b| std::ptr::from_ref(b)),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    }
    .map_err(|err| NetworkError::Crypto(format!("CryptUnprotectData failed: {err}")))?;

    let _guard = LocalMemGuard(out_blob.pbData);
    let len = out_blob.cbData as usize;
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, len) };
    Ok(slice.to_vec())
}
