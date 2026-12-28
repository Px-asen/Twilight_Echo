//! Server credentials backed by DPAPI, Secret Service or Keychain.

#[cfg(any(target_os = "linux", target_os = "macos"))]
use sha2::{Digest, Sha256};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{ServerError, ServerResult};

/// Encrypted JSON or a reference to a platform credential store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerCredentialEnvelope {
    #[serde(rename = "__twilightSecure")]
    pub twilight_secure: bool,
    pub version: u32,
    pub backend: String,
    pub ciphertext: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iv: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

#[cfg(target_os = "linux")]
const SYSTEM_KEYRING_BACKEND: &str = "linux-secret-service";
#[cfg(target_os = "macos")]
const SYSTEM_KEYRING_BACKEND: &str = "macos-keychain";
const MACHINE_BACKEND: &str = "aes-256-gcm-machine";
#[cfg(any(target_os = "linux", target_os = "macos"))]
const KEYRING_SERVICE: &str = "Twilight Echo Server Credentials";

/// Derives canonical path-independent entropy (`"twilight-server-credentials-v1\0<rel>"`),
/// so secrets stay decryptable across backup/restore and profile upgrades under the same account.
pub fn derive_credential_entropy(profile_root: &Path, scope: &str) -> ServerResult<Vec<u8>> {
    let normalized_scope = normalized_credential_scope(profile_root, scope)?;
    let mut entropy = Vec::from(b"twilight-server-credentials-v1\0".as_slice());
    entropy.extend_from_slice(normalized_scope.as_bytes());
    Ok(entropy)
}

fn normalized_credential_scope(profile_root: &Path, scope: &str) -> ServerResult<String> {
    if scope.len() > 8192 {
        return Err(ServerError::InvalidArgument(
            "credential scope exceeds 8192 chars".into(),
        ));
    }
    let prefix = format!(
        "plugin-settings:{}{}",
        profile_root.display(),
        std::path::MAIN_SEPARATOR
    );
    Ok(if let Some(rest) = scope.strip_prefix(&prefix) {
        rest.replace('\\', "/")
    } else {
        scope.replace('\\', "/")
    })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn keyring_account(profile_root: &Path, scope: &str) -> ServerResult<String> {
    let id = crate::profile::read_server_profile(profile_root)?.id;
    Ok(format!(
        "{id}:{}",
        hex::encode(Sha256::digest(scope.as_bytes()))
    ))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn account_from_ciphertext(ciphertext: &str) -> ServerResult<String> {
    String::from_utf8(decode_b64(ciphertext)?).map_err(|_| {
        ServerError::InvalidArgument("credential keyring reference is not valid UTF-8".into())
    })
}

#[cfg(target_os = "linux")]
fn linux_keyring_call<T, F>(operation: F) -> ServerResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    std::thread::spawn(operation)
        .join()
        .map_err(|_| ServerError::Runtime("Linux Secret Service worker panicked".into()))?
        .map_err(ServerError::Runtime)
}

#[cfg(target_os = "linux")]
fn write_system_keyring(account: &str, value: Vec<u8>) -> ServerResult<()> {
    let account = account.to_owned();
    linux_keyring_call(move || {
        futures_lite::future::block_on(async move {
            let keyring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
            let attributes = vec![
                ("application", "twilight-echo"),
                ("account", account.as_str()),
            ];
            keyring
                .create_item(KEYRING_SERVICE, &attributes, oo7::Secret::blob(value), true)
                .await
                .map_err(|e| e.to_string())
        })
    })
    .map_err(|e| ServerError::Runtime(format!("Linux Secret Service unavailable: {e}")))
}

#[cfg(target_os = "linux")]
fn read_system_keyring(account: &str) -> ServerResult<Vec<u8>> {
    let account = account.to_owned();
    linux_keyring_call(move || {
        futures_lite::future::block_on(async move {
            let keyring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
            let attributes = vec![
                ("application", "twilight-echo"),
                ("account", account.as_str()),
            ];
            let mut items = keyring
                .search_items(&attributes)
                .await
                .map_err(|e| e.to_string())?;
            let item = items
                .pop()
                .ok_or_else(|| "credential item not found".to_owned())?;
            Ok(item
                .secret()
                .await
                .map_err(|e| e.to_string())?
                .as_bytes()
                .to_vec())
        })
    })
    .map_err(|e| ServerError::Runtime(format!("Linux Secret Service unavailable: {e}")))
}

#[cfg(target_os = "macos")]
fn write_system_keyring(account: &str, mut value: Vec<u8>) -> ServerResult<()> {
    let result =
        security_framework::passwords::set_generic_password(KEYRING_SERVICE, account, &value);
    value.fill(0);
    result.map_err(|e| ServerError::Runtime(format!("macOS Keychain unavailable: {e}")))
}

#[cfg(target_os = "macos")]
fn read_system_keyring(account: &str) -> ServerResult<Vec<u8>> {
    security_framework::passwords::get_generic_password(KEYRING_SERVICE, account)
        .map_err(|e| ServerError::Runtime(format!("macOS Keychain unavailable: {e}")))
}

fn machine_fallback_enabled() -> bool {
    std::env::var("TWILIGHT_SERVER_CREDENTIALS_BACKEND")
        .ok()
        .is_some_and(|v| v.eq_ignore_ascii_case("machine"))
}

fn protect_machine_fallback(
    scope: &str,
    plaintext: &str,
) -> ServerResult<ServerCredentialEnvelope> {
    use twilight_network::{CredentialCodec, DefaultVaultCodec, MachineKeyIdentity};
    let codec = DefaultVaultCodec::machine_scrypt(MachineKeyIdentity::current());
    let env = codec
        .seal(scope, plaintext)
        .map_err(|e| ServerError::Runtime(e.to_string()))?;
    serde_json::from_value(serde_json::to_value(env)?).map_err(ServerError::from)
}

fn unprotect_machine_fallback(
    scope: &str,
    env: &ServerCredentialEnvelope,
) -> ServerResult<serde_json::Value> {
    use twilight_network::{
        CredentialCodec, DefaultVaultCodec, MachineKeyIdentity, SecureValueEnvelope,
    };
    let network_env: SecureValueEnvelope = serde_json::from_value(serde_json::to_value(env)?)?;
    let plaintext = DefaultVaultCodec::machine_scrypt(MachineKeyIdentity::current())
        .unseal(scope, &network_env)
        .map_err(|e| ServerError::Runtime(e.to_string()))?;
    Ok(serde_json::from_str(&plaintext)?)
}

/// Protects `value` using the current platform's store and a backup-stable scope.
pub fn protect_server_secret(
    profile_root: &Path,
    scope: &str,
    value: &serde_json::Value,
) -> ServerResult<ServerCredentialEnvelope> {
    let normalized_scope = normalized_credential_scope(profile_root, scope)?;
    let mut plaintext = serde_json::to_vec(value)?;
    if plaintext.len() > 1024 * 1024 {
        plaintext.fill(0);
        return Err(ServerError::InvalidArgument(
            "credential payload exceeds 1 MiB limit".into(),
        ));
    }
    if !cfg!(windows) && machine_fallback_enabled() {
        let result = protect_machine_fallback(
            &normalized_scope,
            std::str::from_utf8(&plaintext).expect("serialized JSON is UTF-8"),
        );
        plaintext.fill(0);
        return result;
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let account = keyring_account(profile_root, &normalized_scope)?;
        write_system_keyring(&account, plaintext)?;
        return Ok(ServerCredentialEnvelope {
            twilight_secure: true,
            version: 1,
            backend: SYSTEM_KEYRING_BACKEND.into(),
            ciphertext: encode_b64(account.as_bytes()),
            iv: None,
            tag: None,
        });
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let entropy = derive_credential_entropy(profile_root, scope)?;
        let res = dpapi_protect(&plaintext, &entropy);
        plaintext.fill(0);
        Ok(ServerCredentialEnvelope {
            twilight_secure: true,
            version: 1,
            backend: "windows-dpapi".into(),
            ciphertext: encode_b64(&res?),
            iv: None,
            tag: None,
        })
    }
}

/// Decrypts a `ServerCredentialEnvelope` protected via `protect_server_secret`.
pub fn unprotect_server_secret(
    profile_root: &Path,
    scope: &str,
    env: &ServerCredentialEnvelope,
) -> ServerResult<serde_json::Value> {
    if !env.twilight_secure || env.version != 1 {
        return Err(ServerError::InvalidArgument(
            "credential belongs to another backend; re-authenticate on this server".into(),
        ));
    }
    let normalized_scope = normalized_credential_scope(profile_root, scope)?;
    if env.backend == MACHINE_BACKEND {
        return unprotect_machine_fallback(&normalized_scope, env);
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if env.backend == SYSTEM_KEYRING_BACKEND {
        let stored_account = account_from_ciphertext(&env.ciphertext)?;
        // Early preview references used just the scope digest. Never write to these shared slots.
        let expected = if stored_account.contains(':') {
            keyring_account(profile_root, &normalized_scope)?
        } else {
            hex::encode(Sha256::digest(normalized_scope.as_bytes()))
        };
        if stored_account != expected {
            return Err(ServerError::InvalidArgument(
                "credential scope does not match keyring reference".into(),
            ));
        }
        let mut bytes = read_system_keyring(&stored_account)?;
        let parsed = serde_json::from_slice(&bytes);
        bytes.fill(0);
        return parsed.map_err(ServerError::from);
    }
    if env.backend != "windows-dpapi" {
        return Err(ServerError::InvalidArgument(
            "credential belongs to another backend; re-authenticate on this server".into(),
        ));
    }
    let cipher = decode_b64(&env.ciphertext)?;
    let entropy = derive_credential_entropy(profile_root, scope)?;
    let mut plain = dpapi_unprotect(&cipher, &entropy)?;
    let parsed = serde_json::from_slice(&plain);
    plain.fill(0);
    parsed.map_err(ServerError::from)
}

#[cfg(windows)]
fn dpapi_protect(plaintext: &[u8], entropy: &[u8]) -> ServerResult<Vec<u8>> {
    use core::ptr;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: plaintext.len() as u32,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    let desc: Vec<u16> = "Twilight Echo Server\0".encode_utf16().collect();

    // SAFETY: Valid input blobs and nul-terminated description; freed via `LocalFree`.
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            windows::core::PCWSTR(desc.as_ptr()),
            Some(&entropy_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if let Err(e) = ok {
        return Err(ServerError::Runtime(format!(
            "CryptProtectData failed: {e}"
        )));
    }
    // SAFETY: `out_blob.pbData` is allocated by DPAPI for `cbData` bytes and freed immediately after copy.
    let result = unsafe {
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let vec = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData.cast())));
        let _ = ptr::NonNull::new(out_blob.pbData);
        vec
    };
    Ok(result)
}

#[cfg(windows)]
fn dpapi_unprotect(ciphertext: &[u8], entropy: &[u8]) -> ServerResult<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: ciphertext.len() as u32,
        pbData: ciphertext.as_ptr() as *mut u8,
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    // SAFETY: Valid input blobs; DPAPI output buffer is freed via `LocalFree` after copy.
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            Some(&entropy_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if let Err(e) = ok {
        return Err(ServerError::Runtime(format!(
            "CryptUnprotectData failed: {e}"
        )));
    }
    // SAFETY: `out_blob.pbData` holds `cbData` decrypted bytes allocated by DPAPI.
    let result = unsafe {
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let vec = slice.to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData.cast())));
        vec
    };
    Ok(result)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn dpapi_protect(_plaintext: &[u8], _entropy: &[u8]) -> ServerResult<Vec<u8>> {
    Err(ServerError::Runtime("DPAPI requires Windows".into()))
}

#[cfg(not(windows))]
fn dpapi_unprotect(_ciphertext: &[u8], _entropy: &[u8]) -> ServerResult<Vec<u8>> {
    Err(ServerError::Runtime("DPAPI requires Windows".into()))
}

pub(crate) fn encode_b64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let t = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((t >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((t >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((t >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(t & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub(crate) fn decode_b64(input: &str) -> ServerResult<Vec<u8>> {
    fn val(b: u8) -> ServerResult<u32> {
        match b {
            b'A'..=b'Z' => Ok(u32::from(b - b'A')),
            b'a'..=b'z' => Ok(u32::from(b - b'a' + 26)),
            b'0'..=b'9' => Ok(u32::from(b - b'0' + 52)),
            b'+' | b'-' => Ok(62),
            b'/' | b'_' => Ok(63),
            _ => Err(ServerError::InvalidArgument("invalid base64 byte".into())),
        }
    }
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    let mut out = Vec::with_capacity(cleaned.len() * 3 / 4);
    let mut chunks = cleaned.chunks_exact(4);
    for c in &mut chunks {
        let v = (val(c[0])? << 18) | (val(c[1])? << 12) | (val(c[2])? << 6) | val(c[3])?;
        out.push((v >> 16) as u8);
        out.push((v >> 8) as u8);
        out.push(v as u8);
    }
    let rem = chunks.remainder();
    if rem.len() == 2 {
        let v = (val(rem[0])? << 18) | (val(rem[1])? << 12);
        out.push((v >> 16) as u8);
    } else if rem.len() == 3 {
        let v = (val(rem[0])? << 18) | (val(rem[1])? << 12) | (val(rem[2])? << 6);
        out.push((v >> 16) as u8);
        out.push((v >> 8) as u8);
    }
    Ok(out)
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;
    use crate::initialize_server_profile;
    use serde_json::json;

    #[test]
    fn keyring_references_follow_profile_identity_and_reject_foreign_backends() {
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("first");
        let b = temp.path().join("second");
        let moved = temp.path().join("moved");
        initialize_server_profile(&a, &[]).unwrap();
        initialize_server_profile(&b, &[]).unwrap();
        let account = keyring_account(&a, "plugin/token").unwrap();
        assert_ne!(account, keyring_account(&b, "plugin/token").unwrap());
        std::fs::rename(&a, &moved).unwrap();
        assert_eq!(account, keyring_account(&moved, "plugin/token").unwrap());
        let mut reference = ServerCredentialEnvelope {
            twilight_secure: true,
            version: 1,
            backend: SYSTEM_KEYRING_BACKEND.into(),
            ciphertext: encode_b64(account.as_bytes()),
            iv: None,
            tag: None,
        };
        assert!(matches!(
            unprotect_server_secret(&b, "plugin/token", &reference),
            Err(ServerError::InvalidArgument(_))
        ));
        reference.backend = if cfg!(target_os = "linux") {
            "macos-keychain"
        } else {
            "linux-secret-service"
        }
        .into();
        assert!(matches!(
            unprotect_server_secret(&moved, "plugin/token", &reference),
            Err(ServerError::InvalidArgument(_))
        ));
    }

    #[test]
    #[ignore = "requires a disposable, unlocked system credential store"]
    fn native_keyring_round_trip() {
        assert_eq!(std::env::var("TE_DISPOSABLE_KEYRING").as_deref(), Ok("1"));
        assert!(!machine_fallback_enabled());
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("first");
        let b = temp.path().join("second");
        let snapshot = temp.path().join("backup");
        let moved = temp.path().join("restored");
        initialize_server_profile(&a, &[]).unwrap();
        initialize_server_profile(&b, &[]).unwrap();
        let scope = |root: &Path| format!("plugin-settings:{}/example/token", root.display());
        let first = protect_server_secret(&a, &scope(&a), &json!({"test": 1})).unwrap();
        let second = protect_server_secret(&b, &scope(&b), &json!({"test": 2})).unwrap();
        assert_eq!(first.backend, SYSTEM_KEYRING_BACKEND);
        assert_ne!(first.ciphertext, second.ciphertext);
        crate::backup_server_profile(&a, &snapshot, "1.0.0").unwrap();
        crate::restore_server_profile(&snapshot, &moved, "1.0.0").unwrap();
        assert_eq!(
            unprotect_server_secret(&moved, &scope(&moved), &first).unwrap(),
            json!({"test": 1})
        );
        assert_eq!(
            unprotect_server_secret(&b, &scope(&b), &second).unwrap(),
            json!({"test": 2})
        );
        assert!(unprotect_server_secret(&b, &scope(&b), &first).is_err());
    }
}
