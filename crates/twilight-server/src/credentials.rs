//! Windows DPAPI credential protection with backup/restore-stable entropy (`credentials.ts` parity).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{ServerError, ServerResult};

/// DPAPI-protected JSON credential envelope matching `SecureValueEnvelope` (`credentials.ts:27`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerCredentialEnvelope {
    #[serde(rename = "__twilightSecure")]
    pub twilight_secure: bool,
    pub version: u32,
    pub backend: String,
    pub ciphertext: String,
}

/// Derives canonical path-independent entropy (`"twilight-server-credentials-v1\0<rel>"`),
/// so secrets stay decryptable across backup/restore and profile upgrades under the same account.
pub fn derive_credential_entropy(profile_root: &Path, scope: &str) -> ServerResult<Vec<u8>> {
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
    let normalized_scope = if let Some(rest) = scope.strip_prefix(&prefix) {
        rest.replace('\\', "/")
    } else {
        scope.replace('\\', "/")
    };
    let mut entropy = Vec::from(b"twilight-server-credentials-v1\0".as_slice());
    entropy.extend_from_slice(normalized_scope.as_bytes());
    Ok(entropy)
}

/// Encrypts `value` using Windows DPAPI (`CryptProtectData`, `CRYPTPROTECT_UI_FORBIDDEN`)
/// bound to stable profile-relative entropy.
pub fn protect_server_secret(
    profile_root: &Path,
    scope: &str,
    value: &serde_json::Value,
) -> ServerResult<ServerCredentialEnvelope> {
    let mut plaintext = serde_json::to_vec(value)?;
    if plaintext.len() > 1024 * 1024 {
        plaintext.fill(0);
        return Err(ServerError::InvalidArgument(
            "credential payload exceeds 1 MiB limit".into(),
        ));
    }
    let entropy = derive_credential_entropy(profile_root, scope)?;
    let res = dpapi_protect(&plaintext, &entropy);
    plaintext.fill(0);
    let cipher = res?;
    Ok(ServerCredentialEnvelope {
        twilight_secure: true,
        version: 1,
        backend: "windows-dpapi".into(),
        ciphertext: encode_b64(&cipher),
    })
}

/// Decrypts a `ServerCredentialEnvelope` protected via `protect_server_secret`.
pub fn unprotect_server_secret(
    profile_root: &Path,
    scope: &str,
    env: &ServerCredentialEnvelope,
) -> ServerResult<serde_json::Value> {
    if !env.twilight_secure || env.backend != "windows-dpapi" {
        return Err(ServerError::InvalidArgument(
            "credential belongs to another backend; re-authenticate on this server".into(),
        ));
    }
    let cipher = decode_b64(&env.ciphertext)?;
    let entropy = derive_credential_entropy(profile_root, scope)?;
    let mut plain = dpapi_unprotect(&cipher, &entropy)?;
    let parsed: serde_json::Value = serde_json::from_slice(&plain)?;
    plain.fill(0);
    Ok(parsed)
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

#[cfg(not(windows))]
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
