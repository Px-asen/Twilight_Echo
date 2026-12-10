//! Pure-Rust NetEase Cloud Music Binary Log (`NCBL` v3) encoder/decoder and sequential
//! `_plv` / `_pld` scrobble telemetry builder (`ChaCha20 + 256-bit RSA + zstd`).

use crate::error::{PluginError, Result};
use chacha20::ChaCha20;
use chacha20::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
use num_bigint::BigUint;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

pub const NCBL_MAGIC: &[u8; 4] = b"NCBL";
pub const NCBL_VERSION: u32 = 3;
pub const NCBL_HEADER_LEN: usize = 70;
pub const NCBL_META_MAGIC: u16 = 0x4343;
pub const NCBL_CHUNK_SIZE: usize = 0x8000;

const NCBL_RSA_N_HEX: &str = "fd90bd466ff9bc8a3fec2fbcf263b90d5c564879fa5d7aab89b31c1d5cb4139d";
const NCBL_RSA_E: u32 = 65_537;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NcblBuildResult {
    pub file_name: String,
    pub bytes: Vec<u8>,
    pub frame_count: u32,
    pub key_a: [u8; 32],
    pub key_b: [u8; 32],
    pub log_uuid: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NcblDecodedPayload {
    pub version: u32,
    pub uuid_bytes: [u8; 16],
    pub key_b: [u8; 32],
    pub base_seq: u32,
    pub last_seq: u32,
    pub meta_json: String,
    pub records_ndjson: String,
}

/// Applies ChaCha20 keystream starting at the specified 64-byte block counter.
pub fn chacha20_xor_at_counter(
    key: &[u8; 32],
    nonce: &[u8; 12],
    counter: u32,
    input: &[u8],
) -> Vec<u8> {
    let mut out = input.to_vec();
    let mut cipher = ChaCha20::new(key.into(), nonce.into());
    cipher.seek((counter as u64) * 64);
    cipher.apply_keystream(&mut out);
    out
}

/// Computes `keyB = keyA^65537 mod N` (256-bit textbook RSA).
pub fn rsa256_encrypt_key_a(key_a: &[u8; 32]) -> Result<[u8; 32]> {
    let n = BigUint::parse_bytes(NCBL_RSA_N_HEX.as_bytes(), 16)
        .ok_or_else(|| PluginError::Security("invalid NCBL RSA modulus".into()))?;
    let m = BigUint::from_bytes_be(key_a);
    let e = BigUint::from(NCBL_RSA_E);
    let c = m.modpow(&e, &n);
    let raw = c.to_bytes_be();
    let mut key_b = [0u8; 32];
    if raw.len() > 32 {
        return Err(PluginError::Security(
            "NCBL RSA result overflowed 32 bytes".into(),
        ));
    }
    let offset = 32 - raw.len();
    key_b[offset..].copy_from_slice(&raw);
    Ok(key_b)
}

/// Encodes NCBL v3 meta JSON + NDJSON records using a random or caller-supplied `keyA`.
pub fn encode_ncbl_v3(
    file_name: impl Into<String>,
    meta_json: &str,
    records_ndjson: &str,
    base_seq: u32,
    trailing: &[u8],
    explicit_key_a: Option<[u8; 32]>,
) -> Result<NcblBuildResult> {
    let mut key_a = explicit_key_a.unwrap_or_else(|| {
        let mut buf = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut buf);
        buf
    });
    key_a[0] = key_a[0].min(0xa2);
    let key_b = rsa256_encrypt_key_a(&key_a)?;

    let uuid = Uuid::new_v4();
    let uuid_bytes = *uuid.as_bytes();
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&uuid_bytes[..12]);
    let counter = u32::from_le_bytes([
        uuid_bytes[12],
        uuid_bytes[13],
        uuid_bytes[14],
        uuid_bytes[15],
    ]) >> 2;

    let meta_cipher = chacha20_xor_at_counter(&key_b, &nonce, counter, meta_json.as_bytes());
    let mut meta_block = Vec::with_capacity(4 + meta_cipher.len());
    meta_block.extend_from_slice(&NCBL_META_MAGIC.to_le_bytes());
    meta_block.extend_from_slice(&(meta_cipher.len() as u16).to_le_bytes());
    meta_block.extend_from_slice(&meta_cipher);

    let compressed = zstd::bulk::compress(records_ndjson.as_bytes(), 0)
        .map_err(|e| PluginError::Other(format!("NCBL zstd compress failed: {e}")))?;

    let mut body_frames = Vec::new();
    let mut frame_count: u32 = 0;
    let mut seq = base_seq;

    for chunk in compressed.chunks(NCBL_CHUNK_SIZE) {
        let cipher_chunk = chacha20_xor_at_counter(&key_a, &nonce, counter, chunk);
        body_frames.extend_from_slice(&(cipher_chunk.len() as u16).to_le_bytes());
        body_frames.extend_from_slice(&seq.to_le_bytes());
        body_frames.extend_from_slice(&cipher_chunk);
        seq = seq.wrapping_add(1);
        frame_count += 1;
    }

    if frame_count == 0 {
        let cipher_chunk = chacha20_xor_at_counter(&key_a, &nonce, counter, &compressed);
        body_frames.extend_from_slice(&(cipher_chunk.len() as u16).to_le_bytes());
        body_frames.extend_from_slice(&seq.to_le_bytes());
        body_frames.extend_from_slice(&cipher_chunk);
        frame_count = 1;
    }

    let last_seq = base_seq + frame_count.saturating_sub(1);
    let data_offset = (NCBL_HEADER_LEN + meta_block.len()) as u16;

    let mut out =
        Vec::with_capacity(NCBL_HEADER_LEN + meta_block.len() + body_frames.len() + trailing.len());
    out.extend_from_slice(NCBL_MAGIC);
    out.extend_from_slice(&NCBL_VERSION.to_le_bytes());
    out.extend_from_slice(&data_offset.to_le_bytes());
    out.extend_from_slice(&uuid_bytes);
    out.extend_from_slice(&key_b);
    out.extend_from_slice(&base_seq.to_le_bytes());
    out.extend_from_slice(&last_seq.to_le_bytes());
    out.extend_from_slice(&(trailing.len() as u32).to_le_bytes());
    debug_assert_eq!(out.len(), NCBL_HEADER_LEN);

    out.extend_from_slice(&meta_block);
    out.extend_from_slice(&body_frames);
    out.extend_from_slice(trailing);

    Ok(NcblBuildResult {
        file_name: file_name.into(),
        bytes: out,
        frame_count,
        key_a,
        key_b,
        log_uuid: uuid.to_string(),
    })
}

/// Decodes and verifies an NCBL v3 binary blob when `key_a` is known (used for protocol parity tests).
pub fn decode_ncbl_v3_with_key_a(blob: &[u8], key_a: &[u8; 32]) -> Result<NcblDecodedPayload> {
    if blob.len() < NCBL_HEADER_LEN {
        return Err(PluginError::InvalidInput(
            "NCBL payload shorter than 70 bytes".into(),
        ));
    }
    if &blob[0..4] != NCBL_MAGIC {
        return Err(PluginError::InvalidInput("invalid NCBL magic".into()));
    }
    let version = u32::from_le_bytes(blob[4..8].try_into().unwrap());
    if version != NCBL_VERSION {
        return Err(PluginError::InvalidInput(format!(
            "unsupported NCBL version {version}"
        )));
    }
    let data_offset = u16::from_le_bytes(blob[8..10].try_into().unwrap()) as usize;
    let uuid_bytes: [u8; 16] = blob[10..26].try_into().unwrap();
    let key_b: [u8; 32] = blob[26..58].try_into().unwrap();
    let base_seq = u32::from_le_bytes(blob[58..62].try_into().unwrap());
    let last_seq = u32::from_le_bytes(blob[62..66].try_into().unwrap());
    let trailing_len = u32::from_le_bytes(blob[66..70].try_into().unwrap()) as usize;

    if data_offset < NCBL_HEADER_LEN || data_offset > blob.len().saturating_sub(trailing_len) {
        return Err(PluginError::InvalidInput("invalid NCBL data_offset".into()));
    }
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&uuid_bytes[..12]);
    let counter = u32::from_le_bytes([
        uuid_bytes[12],
        uuid_bytes[13],
        uuid_bytes[14],
        uuid_bytes[15],
    ]) >> 2;

    let meta_block = &blob[NCBL_HEADER_LEN..data_offset];
    if meta_block.len() < 4 {
        return Err(PluginError::InvalidInput("missing NCBL meta block".into()));
    }
    let meta_magic = u16::from_le_bytes(meta_block[0..2].try_into().unwrap());
    if meta_magic != NCBL_META_MAGIC {
        return Err(PluginError::InvalidInput("invalid NCBL meta magic".into()));
    }
    let meta_len = u16::from_le_bytes(meta_block[2..4].try_into().unwrap()) as usize;
    if meta_block.len() < 4 + meta_len {
        return Err(PluginError::InvalidInput(
            "truncated NCBL meta block".into(),
        ));
    }
    let meta_plain = chacha20_xor_at_counter(&key_b, &nonce, counter, &meta_block[4..4 + meta_len]);
    let meta_json = String::from_utf8(meta_plain)
        .map_err(|e| PluginError::InvalidInput(format!("NCBL meta is not UTF-8: {e}")))?;

    let expected_key_b = rsa256_encrypt_key_a(key_a)?;
    if expected_key_b != key_b {
        return Err(PluginError::Security(
            "NCBL keyA does not match header keyB".into(),
        ));
    }

    let body_end = blob.len().saturating_sub(trailing_len);
    let mut pos = data_offset;
    let mut compressed = Vec::new();
    while pos < body_end {
        if pos + 6 > body_end {
            return Err(PluginError::InvalidInput(
                "truncated NCBL frame header".into(),
            ));
        }
        let frame_len = u16::from_le_bytes(blob[pos..pos + 2].try_into().unwrap()) as usize;
        pos += 2;
        let _seq = u32::from_le_bytes(blob[pos..pos + 4].try_into().unwrap());
        pos += 4;
        if pos + frame_len > body_end {
            return Err(PluginError::InvalidInput(
                "truncated NCBL frame payload".into(),
            ));
        }
        let plain_chunk =
            chacha20_xor_at_counter(key_a, &nonce, counter, &blob[pos..pos + frame_len]);
        compressed.extend_from_slice(&plain_chunk);
        pos += frame_len;
    }

    let decompressed = zstd::bulk::decompress(&compressed, 16 * 1024 * 1024)
        .map_err(|e| PluginError::InvalidInput(format!("NCBL zstd decompress failed: {e}")))?;
    let records_ndjson = String::from_utf8(decompressed)
        .map_err(|e| PluginError::InvalidInput(format!("NCBL records are not UTF-8: {e}")))?;

    Ok(NcblDecodedPayload {
        version,
        uuid_bytes,
        key_b,
        base_seq,
        last_seq,
        meta_json,
        records_ndjson,
    })
}

/// Metadata parameters required to construct paired `_plv` + `_pld` scrobble NCBL uploads.
#[derive(Debug, Clone)]
pub struct ScrobbleNcblRequest {
    pub song_id: String,
    pub source_id: String,
    pub source_type: String,
    pub played_seconds: u64,
    pub device_id: String,
    pub os: String,
    pub app_ver: String,
    pub user_id: String,
    pub timestamp_ms: i64,
    pub end_action: String,
    pub bitrate: u32,
}

/// Builds both `_plv` (video/audio playback metric) and `_pld` (detailed duration telemetry)
/// NCBL v3 payloads matching NetEase's `scrobble/v1` upload protocol.
pub fn build_scrobble_ncbl_pair(
    req: &ScrobbleNcblRequest,
) -> Result<(NcblBuildResult, NcblBuildResult)> {
    let meta = build_ncbl_meta_json(req);
    let play_uuid = Uuid::new_v4().simple().to_string();

    let mut plv_record = Map::new();
    plv_record.insert("action".into(), Value::String("play".into()));
    plv_record.insert(
        "json".into(),
        serde_json::json!({
            "id": req.song_id,
            "type": "song",
            "source": req.source_type,
            "sourceid": req.source_id,
            "uuid": play_uuid,
            "time": req.played_seconds,
            "end": req.end_action,
            "bitrate": req.bitrate,
        }),
    );
    plv_record.insert("time".into(), Value::from(req.timestamp_ms));
    let plv_ndjson = format!("{}\n", serde_json::to_string(&Value::Object(plv_record))?);

    let mut pld_record = Map::new();
    pld_record.insert("action".into(), Value::String("playduration".into()));
    pld_record.insert(
        "json".into(),
        serde_json::json!({
            "id": req.song_id,
            "type": "song",
            "duration": req.played_seconds,
            "source": req.source_type,
            "sourceid": req.source_id,
            "uuid": play_uuid,
        }),
    );
    pld_record.insert("time".into(), Value::from(req.timestamp_ms));
    let pld_ndjson = format!("{}\n", serde_json::to_string(&Value::Object(pld_record))?);

    let plv_name = format!("ncmlog_{}_plv.ncbl", req.timestamp_ms);
    let pld_name = format!("ncmlog_{}_pld.ncbl", req.timestamp_ms);

    let plv = encode_ncbl_v3(plv_name, &meta, &plv_ndjson, 1, &[], None)?;
    let pld = encode_ncbl_v3(pld_name, &meta, &pld_ndjson, 1, &[], None)?;
    Ok((plv, pld))
}

fn build_ncbl_meta_json(req: &ScrobbleNcblRequest) -> String {
    serde_json::json!({
        "os": req.os,
        "appver": req.app_ver,
        "deviceId": req.device_id,
        "uid": req.user_id,
        "time": req.timestamp_ms,
    })
    .to_string()
}

/// Builds a `multipart/form-data` request body wrapping a single NCBL file upload (`field = "file"`).
pub fn build_ncbl_multipart_body(boundary: &str, file_name: &str, bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}
