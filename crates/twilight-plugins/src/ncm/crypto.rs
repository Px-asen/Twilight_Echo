//! NetEase Cloud Music request/response ciphers: WEAPI, EAPI, XEAPI (X25519 + AES-GCM + ECB),
//! LINUXAPI, anonymous device-id registration helpers, and QR PNG data-URI generation.

use crate::error::{PluginError, Result};
use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockEncryptMut, KeyIvInit};
use aes::{Aes128, Aes256};
use aes_gcm::aead::{Aead, KeyInit as GcmKeyInit, Payload};
use aes_gcm::{Aes128Gcm, Nonce as GcmNonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use hmac::{Hmac, Mac};
use md5::{Digest as _, Md5};
use num_bigint::BigUint;
use qrcode::QrCode;
use rand::RngCore;
use rsa::RsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::traits::PublicKeyParts;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

const IV: &[u8; 16] = b"0102030405060708";
const PRESET_KEY: &[u8; 16] = b"0CoJUm6Qyw8W8jud";
const LINUXAPI_KEY: &[u8; 16] = b"rFgB&h#%2?^eDg:Q";
const EAPI_KEY: &[u8; 16] = b"e82ckenh8dichen8";
const BASE62: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const ID_XOR_KEY_1: &[u8] = b"3go8&$8*3*3h0k(2)2";

const WEAPI_RSA_PEM: &str = "\
-----BEGIN PUBLIC KEY-----\n\
MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDgtQn2JZ34ZC28NWYpAUd98iZ3\n\
7BUrX/aKzmFbt7clFSs6sXqHauqKWqdtLkF2KexO40H1YTX8z2lSgBBOAxLsvakl\n\
V8k4cBFK9snQXE9/DDaFt6Rr7iVZMldczhC0JNgTz+SHXT6CBHuX3e9SdB1Ua44o\n\
ncaTWz7OBGLbCiK45wIDAQAB\n\
-----END PUBLIC KEY-----";

const XEAPI_STATIC_KEY_HEX: &str =
    "ab1d5a430f6bb04a3f01e81ddd72bd916d5ce591248ac128714806d7f8fb1b84";
const XEAPI_SIGN_KEY: &[u8] =
    b"mUHCwVNWJbunMqAHf5MImuirT6plvs6VSFW62MGHstFQxhBGdEoIhLItH3djc4+FB/OKty3+lL2rGeoFBpVe5g==";

type HmacSha256 = Hmac<Sha256>;
type Aes128CbcEnc = cbc::Encryptor<Aes128>;
type Aes128EcbEnc = ecb_helpers::EcbEncryptor<Aes128>;
type Aes128EcbDec = ecb_helpers::EcbDecryptor<Aes128>;
type Aes256EcbEnc = ecb_helpers::EcbEncryptor<Aes256>;

mod ecb_helpers {
    use aes::cipher::generic_array::GenericArray;
    use aes::cipher::typenum::Unsigned;
    use aes::cipher::{BlockCipher, BlockDecrypt, BlockEncrypt, BlockSizeUser, KeyInit};

    pub struct EcbEncryptor<C>(C);
    pub struct EcbDecryptor<C>(C);

    impl<C: BlockCipher + BlockEncrypt + BlockSizeUser + KeyInit> EcbEncryptor<C> {
        pub fn new_from_slice(key: &[u8]) -> Result<Self, &'static str> {
            KeyInit::new_from_slice(key)
                .map(Self)
                .map_err(|_| "invalid key length")
        }

        pub fn encrypt_padded_vec(&self, data: &[u8]) -> Vec<u8> {
            let bs = C::BlockSize::to_usize();
            let pad = bs - (data.len() % bs);
            let mut buf = Vec::with_capacity(data.len() + pad);
            buf.extend_from_slice(data);
            buf.resize(data.len() + pad, pad as u8);
            for chunk in buf.chunks_exact_mut(bs) {
                let block = GenericArray::from_mut_slice(chunk);
                self.0.encrypt_block(block);
            }
            buf
        }
    }

    impl<C: BlockCipher + BlockDecrypt + BlockSizeUser + KeyInit> EcbDecryptor<C> {
        pub fn new_from_slice(key: &[u8]) -> Result<Self, &'static str> {
            KeyInit::new_from_slice(key)
                .map(Self)
                .map_err(|_| "invalid key length")
        }

        pub fn decrypt_padded_vec(&self, data: &[u8]) -> Result<Vec<u8>, &'static str> {
            let bs = C::BlockSize::to_usize();
            if data.is_empty() || !data.len().is_multiple_of(bs) {
                return Err("ciphertext length not block-aligned");
            }
            let mut buf = data.to_vec();
            for chunk in buf.chunks_exact_mut(bs) {
                let block = GenericArray::from_mut_slice(chunk);
                self.0.decrypt_block(block);
            }
            let Some(&last) = buf.last() else {
                return Err("empty buffer");
            };
            let pad = last as usize;
            if pad == 0 || pad > bs || pad > buf.len() {
                return Err("invalid PKCS7 padding");
            }
            if !buf[buf.len() - pad..].iter().all(|&b| b == last) {
                return Err("invalid PKCS7 padding bytes");
            }
            buf.truncate(buf.len() - pad);
            Ok(buf)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeapiParams {
    pub params: String,
    pub enc_sec_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EapiParams {
    pub params: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinuxApiParams {
    pub eparams: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XeapiEncryptedPayload {
    pub params: String,
    pub s_header: String,
    pub b_header: String,
    pub r_header: String,
}

fn aes_128_cbc_pkcs7_b64(plaintext: &[u8], key: &[u8; 16], iv: &[u8; 16]) -> Result<String> {
    let enc = Aes128CbcEnc::new(key.into(), iv.into());
    let mut buf = vec![0u8; plaintext.len() + 16];
    buf[..plaintext.len()].copy_from_slice(plaintext);
    let ct = enc
        .encrypt_padded_mut::<Pkcs7>(&mut buf, plaintext.len())
        .map_err(|e| PluginError::Security(format!("AES-128-CBC encrypt padding failed: {e}")))?;
    Ok(B64.encode(ct))
}

fn aes_128_ecb_pkcs7(plaintext: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    let enc = Aes128EcbEnc::new_from_slice(key)
        .map_err(|e| PluginError::Security(format!("AES-128-ECB key error: {e}")))?;
    Ok(enc.encrypt_padded_vec(plaintext))
}

fn aes_128_ecb_decrypt_pkcs7(ciphertext: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    let dec = Aes128EcbDec::new_from_slice(key)
        .map_err(|e| PluginError::Security(format!("AES-128-ECB key error: {e}")))?;
    dec.decrypt_padded_vec(ciphertext)
        .map_err(|e| PluginError::Security(format!("AES-128-ECB decrypt error: {e}")))
}

fn aes_256_ecb_pkcs7(plaintext: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    let enc = Aes256EcbEnc::new_from_slice(key)
        .map_err(|e| PluginError::Security(format!("AES-256-ECB key error: {e}")))?;
    Ok(enc.encrypt_padded_vec(plaintext))
}

fn rsa_no_padding_weapi(secret_key_reversed: &[u8]) -> Result<String> {
    let pub_key = RsaPublicKey::from_public_key_pem(WEAPI_RSA_PEM)
        .map_err(|e| PluginError::Security(format!("WEAPI RSA PEM load failed: {e}")))?;
    let n = BigUint::from_bytes_be(&pub_key.n().to_bytes_be());
    let e = BigUint::from_bytes_be(&pub_key.e().to_bytes_be());
    let m = BigUint::from_bytes_be(secret_key_reversed);
    let c = m.modpow(&e, &n);
    let mut raw = c.to_bytes_be();
    let mod_len = pub_key.size();
    if raw.len() < mod_len {
        let mut padded = vec![0u8; mod_len - raw.len()];
        padded.extend_from_slice(&raw);
        raw = padded;
    }
    Ok(hex_lower(&raw))
}

/// Encrypts a JSON object string using NetEase WEAPI double AES-128-CBC + textbook RSA-1024.
pub fn weapi(json_text: &str) -> Result<WeapiParams> {
    let mut rng_buf = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut rng_buf);
    let mut secret_key = [0u8; 16];
    for (i, b) in rng_buf.iter().enumerate() {
        secret_key[i] = BASE62[(*b as usize) % BASE62.len()];
    }

    let first_b64 = aes_128_cbc_pkcs7_b64(json_text.as_bytes(), PRESET_KEY, IV)?;
    let params = aes_128_cbc_pkcs7_b64(first_b64.as_bytes(), &secret_key, IV)?;

    let mut reversed = secret_key;
    reversed.reverse();
    let enc_sec_key = rsa_no_padding_weapi(&reversed)?;

    Ok(WeapiParams {
        params,
        enc_sec_key,
    })
}

/// Encrypts `(url, json_text)` using NetEase EAPI (`nobody...use...md5forencrypt` + AES-128-ECB hex).
pub fn eapi(url: &str, json_text: &str) -> Result<EapiParams> {
    let message = format!("nobody{url}use{json_text}md5forencrypt");
    let digest = hex_md5(message.as_bytes());
    let data = format!("{url}-36cd479b6b5-{json_text}-36cd479b6b5-{digest}");
    let encrypted = aes_128_ecb_pkcs7(data.as_bytes(), EAPI_KEY)?;
    Ok(EapiParams {
        params: hex_upper(&encrypted),
    })
}

/// Encrypts a JSON string for NetEase LINUXAPI (`{ method, url, params }`).
pub fn linuxapi(json_text: &str) -> Result<LinuxApiParams> {
    let encrypted = aes_128_ecb_pkcs7(json_text.as_bytes(), LINUXAPI_KEY)?;
    Ok(LinuxApiParams {
        eparams: hex_upper(&encrypted),
    })
}

/// Decrypts an EAPI response body (accepts raw bytes or hex string, and transparently gunzips `x-aeapi`).
pub fn eapi_res_decrypt(raw: &[u8]) -> Result<Vec<u8>> {
    let cipher_bytes = if raw.len().is_multiple_of(2) && raw.iter().all(|b| b.is_ascii_hexdigit()) {
        decode_hex(&String::from_utf8_lossy(raw))?
    } else {
        raw.to_vec()
    };

    let decrypted = aes_128_ecb_decrypt_pkcs7(&cipher_bytes, EAPI_KEY)?;
    if decrypted.starts_with(&[0x1f, 0x8b]) {
        use std::io::Read;
        let mut decoder = flate2::read::GzDecoder::new(decrypted.as_slice());
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .map_err(|e| PluginError::Other(format!("failed gunzipping x-aeapi response: {e}")))?;
        return Ok(out);
    }
    Ok(decrypted)
}

/// Computes XEAPI request HMAC-SHA256 signature header (`timestamp + nonce` signed with `XEAPI_SIGN_KEY`).
pub fn xeapi_sign(timestamp: &str, nonce: &str) -> Result<String> {
    let mut mac = <HmacSha256 as hmac::Mac>::new_from_slice(XEAPI_SIGN_KEY)
        .map_err(|e| PluginError::Security(format!("xeapi hmac init failed: {e}")))?;
    mac.update(timestamp.as_bytes());
    mac.update(nonce.as_bytes());
    Ok(B64.encode(mac.finalize().into_bytes()))
}

/// Wraps a dynamic 16-byte XEAPI session key with X25519 ECDH + double HMAC-SHA256 + AES-128-GCM (`S`),
/// obfuscated mid (`B`), static `R`, and AES-128-ECB `params`.
pub fn xeapi_encrypt_with_server_key(
    server_pub_raw: &[u8; 32],
    dyn_key: &[u8; 16],
    os: &str,
    sk: &str,
    version: &str,
    sess_id: &str,
    payload_json: &str,
) -> Result<XeapiEncryptedPayload> {
    let ephem_secret = x25519_dalek::StaticSecret::random_from_rng(rand::rngs::OsRng);
    let ephem_pub = x25519_dalek::PublicKey::from(&ephem_secret);
    let server_pub = x25519_dalek::PublicKey::from(*server_pub_raw);
    let shared = ephem_secret.diffie_hellman(&server_pub);

    let mut prk_mac = <HmacSha256 as hmac::Mac>::new_from_slice(&[0u8; 32])
        .map_err(|e| PluginError::Security(format!("xeapi hkdf extract failed: {e}")))?;
    prk_mac.update(shared.as_bytes());
    let prk = prk_mac.finalize().into_bytes();

    let mut expand_mac = <HmacSha256 as hmac::Mac>::new_from_slice(&prk)
        .map_err(|e| PluginError::Security(format!("xeapi hkdf expand failed: {e}")))?;
    expand_mac.update(ephem_pub.as_bytes());
    expand_mac.update(&[1u8]);
    let okm = expand_mac.finalize().into_bytes();
    let aes_key = &okm[..16];

    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let gcm = Aes128Gcm::new_from_slice(aes_key)
        .map_err(|e| PluginError::Security(format!("xeapi gcm init failed: {e}")))?;
    let s_plain = format!("{}|{os}|{sk}", B64.encode(dyn_key));
    let s_sealed = gcm
        .encrypt(GcmNonce::from_slice(&iv), Payload::from(s_plain.as_bytes()))
        .map_err(|e| PluginError::Security(format!("xeapi gcm encrypt failed: {e}")))?;

    let mut s_blob = Vec::with_capacity(32 + 12 + s_sealed.len());
    s_blob.extend_from_slice(ephem_pub.as_bytes());
    s_blob.extend_from_slice(&iv);
    s_blob.extend_from_slice(&s_sealed);

    let mid_plain = xeapi_mid_transform();
    let b_bytes = aes_128_ecb_pkcs7(mid_plain.as_bytes(), dyn_key)?;

    let static_key = decode_hex(XEAPI_STATIC_KEY_HEX)?;
    let r_plain = format!("{version}|{sess_id}");
    let r_bytes = aes_256_ecb_pkcs7(r_plain.as_bytes(), &static_key)?;

    let params_ct = aes_128_ecb_pkcs7(payload_json.as_bytes(), dyn_key)?;

    Ok(XeapiEncryptedPayload {
        params: hex_upper(&params_ct),
        s_header: B64.encode(s_blob),
        b_header: B64.encode(b_bytes),
        r_header: B64.encode(r_bytes),
    })
}

pub fn xeapi_decrypt_response(raw: &[u8], dyn_key: &[u8; 16]) -> Result<Vec<u8>> {
    let cipher_bytes = if raw.len().is_multiple_of(2) && raw.iter().all(|b| b.is_ascii_hexdigit()) {
        decode_hex(&String::from_utf8_lossy(raw))?
    } else {
        raw.to_vec()
    };
    aes_128_ecb_decrypt_pkcs7(&cipher_bytes, dyn_key)
}

fn xeapi_mid_transform() -> String {
    let mut rnd = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut rnd);
    let xored: Vec<u8> = rnd
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ ID_XOR_KEY_1[i % ID_XOR_KEY_1.len()])
        .collect();
    let b64 = B64.encode(xored);
    let rot = (rnd[0] as usize & 0x0f) % b64.len().max(1);
    format!("{}{}", &b64[rot..], &b64[..rot])
}

/// Generates a 52-character uppercase hex NCM device ID matching NetEase client expectations.
pub fn generate_device_id() -> String {
    let mut bytes = [0u8; 26];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex_upper(&bytes)
}

/// Encodes NetEase anonymous username payload (`deviceId` XOR-obfuscated -> MD5 -> Base64).
pub fn cloudmusic_dll_encode_id(device_id: &str) -> String {
    let xored: Vec<u8> = device_id
        .as_bytes()
        .iter()
        .enumerate()
        .map(|(i, &b)| b ^ ID_XOR_KEY_1[i % ID_XOR_KEY_1.len()])
        .collect();
    let digest = Md5::digest(&xored);
    let inner = format!("{device_id} {}", B64.encode(digest));
    B64.encode(inner.as_bytes())
}

/// Renders a QR login URL directly into a crisp `data:image/png;base64,...` data URI using pure Rust (`qrcode` + `png`).
pub fn render_qr_png_data_uri(url: &str, module_px: u32) -> Result<String> {
    qr_png(url,module_px,4)
}
/// The account card has its own white scan frame. Match the renderer's one-module
/// padding without shrinking the symbol a second time inside that frame.
pub fn render_framed_qr_png_data_uri(url: &str, module_px: u32) -> Result<String> {
    qr_png(url,module_px,1)
}
fn qr_png(url:&str,module_px:u32,quiet:usize)->Result<String>{
    let code = QrCode::new(url.as_bytes())
        .map_err(|e| PluginError::Other(format!("QR generation failed: {e}")))?;
    let modules = code.to_colors();
    let side = code.width();
    let total_modules = side + quiet * 2;
    let scale = (module_px.max(2)) as usize;
    let img_px = total_modules * scale;

    let mut pixels = vec![255u8; img_px * img_px];
    for my in 0..side {
        for mx in 0..side {
            let dark = matches!(modules[my * side + mx], qrcode::Color::Dark);
            if dark {
                let start_y = (my + quiet) * scale;
                let start_x = (mx + quiet) * scale;
                for dy in 0..scale {
                    let row = (start_y + dy) * img_px;
                    for dx in 0..scale {
                        pixels[row + start_x + dx] = 0;
                    }
                }
            }
        }
    }

    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, img_px as u32, img_px as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| PluginError::Other(format!("PNG header encode failed: {e}")))?;
        writer
            .write_image_data(&pixels)
            .map_err(|e| PluginError::Other(format!("PNG pixel encode failed: {e}")))?;
    }

    Ok(format!("data:image/png;base64,{}", B64.encode(&png_bytes)))
}

pub fn hex_md5(data: &[u8]) -> String {
    let digest = Md5::digest(data);
    hex_lower(&digest)
}

pub fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn hex_upper(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02X}");
    }
    out
}

pub fn decode_hex(s: &str) -> Result<Vec<u8>> {
    let clean = s.trim();
    if !clean.len().is_multiple_of(2) {
        return Err(PluginError::InvalidInput("odd hex length".into()));
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        let byte = u8::from_str_radix(&clean[i..i + 2], 16).map_err(|e| {
            PluginError::InvalidInput(format!("invalid hex `{}`: {e}", &clean[i..i + 2]))
        })?;
        out.push(byte);
    }
    Ok(out)
}
