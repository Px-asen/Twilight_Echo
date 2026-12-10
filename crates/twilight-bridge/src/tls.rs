//! Self-signed X.509 TLS identities, SHA-256 fingerprint pinning, and `approval-v2` verification codes.
//!
//! Uses `ring` (ECDSA P-256 + SHA-256) with deterministic ASN.1 DER encoding to avoid any
//! build-time C/OpenSSL dependency, paired with `rustls` (`aws-lc-rs` crypto provider) for
//! runtime TLSv1.2+ transport and constant-time certificate pinning.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error as RustlsError, ServerConfig, SignatureScheme,
};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::{BridgeError, BridgeResult};

const PEM_CERT_BEGIN: &str = "-----BEGIN CERTIFICATE-----";
const PEM_CERT_END: &str = "-----END CERTIFICATE-----";
const PEM_KEY_BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
const PEM_KEY_END: &str = "-----END PRIVATE KEY-----";

/// Long-lived desktop TLS keypair, certificate, and lowercase 64-hex SHA-256 DER fingerprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTlsIdentity {
    pub key: String,
    pub cert: String,
    pub fingerprint: String,
}

impl RemoteTlsIdentity {
    /// Generates a fresh self-signed ECDSA P-256 certificate valid for LAN IPv4/localhost TLS.
    pub fn generate(common_name: &str) -> BridgeResult<Self> {
        let name = if common_name.trim().is_empty() {
            "Twilight Echo"
        } else {
            common_name.trim()
        };
        let rng = SystemRandom::new();
        let pkcs8_doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
            .map_err(|_| BridgeError::Tls("failed to generate P-256 keypair".into()))?;
        let keypair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8_doc.as_ref(), &rng)
                .map_err(|_| BridgeError::Tls("failed to parse generated P-256 keypair".into()))?;

        let mut serial = [0u8; 16];
        getrandom::fill(&mut serial)
            .map_err(|e| BridgeError::Tls(format!("entropy error: {e}")))?;
        serial[0] &= 0x7f;
        serial[0] |= 0x01; // positive non-zero DER INTEGER

        let tbs = encode_tbs_certificate(&serial, name, keypair.public_key().as_ref());
        let sig = keypair
            .sign(&rng, &tbs)
            .map_err(|_| BridgeError::Tls("failed to sign self-signed X.509 cert".into()))?;

        let sig_alg_seq = encode_ecdsa_sha256_alg_id();
        let sig_bit_string = der_bit_string(0, sig.as_ref());
        let cert_der = der_sequence(&[&tbs, &sig_alg_seq, &sig_bit_string]);

        let cert = encode_pem(PEM_CERT_BEGIN, PEM_CERT_END, &cert_der);
        let key = encode_pem(PEM_KEY_BEGIN, PEM_KEY_END, pkcs8_doc.as_ref());
        let fingerprint = sha256_hex(&cert_der);

        Ok(Self {
            key,
            cert,
            fingerprint,
        })
    }

    /// Reconstructs an identity from existing PEM strings and recomputes its SHA-256 fingerprint.
    pub fn from_pem(cert: String, key: String) -> BridgeResult<Self> {
        let fingerprint = certificate_fingerprint(&cert)?;
        Ok(Self {
            key,
            cert,
            fingerprint,
        })
    }

    /// Loads an existing identity from disk or atomically generates and persists a new one.
    pub fn load_or_generate(path: &Path, common_name: &str) -> BridgeResult<Self> {
        if path.exists() {
            let raw = fs::read_to_string(path)?;
            if let Ok(parsed) = serde_json::from_str::<Self>(&raw) {
                if !parsed.cert.is_empty() && !parsed.key.is_empty() {
                    return Self::from_pem(parsed.cert, parsed.key);
                }
            }
        }
        let identity = Self::generate(common_name)?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&identity)?)?;
        fs::rename(&tmp, path)?;
        Ok(identity)
    }

    /// Decodes the PEM certificate into `rustls` DER bytes.
    pub fn certificate_der(&self) -> BridgeResult<CertificateDer<'static>> {
        let der = decode_pem(&self.cert, PEM_CERT_BEGIN, PEM_CERT_END)?;
        Ok(CertificateDer::from(der))
    }

    /// Decodes the PKCS#8 PEM private key into `rustls` DER bytes.
    pub fn private_key_der(&self) -> BridgeResult<PrivateKeyDer<'static>> {
        let der = decode_pem(&self.key, PEM_KEY_BEGIN, PEM_KEY_END)?;
        Ok(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(der)))
    }

    /// Builds a `rustls::ServerConfig` using the explicit `aws_lc_rs` provider (TLSv1.2+).
    pub fn server_config(&self) -> BridgeResult<Arc<ServerConfig>> {
        let cert = self.certificate_der()?;
        let key = self.private_key_der()?;
        let provider = Arc::new(aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| BridgeError::Tls(e.to_string()))?
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .map_err(|e| BridgeError::Tls(e.to_string()))?;
        Ok(Arc::new(config))
    }
}

/// Computes lowercase hex SHA-256 of the X.509 certificate DER body inside a PEM string.
pub fn certificate_fingerprint(cert_pem: &str) -> BridgeResult<String> {
    let der = decode_pem(cert_pem, PEM_CERT_BEGIN, PEM_CERT_END)?;
    Ok(sha256_hex(&der))
}

/// Computes lowercase hex SHA-256 of raw bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    bytes_to_lower_hex(&digest)
}

/// Encodes bytes into lowercase hex.
pub fn bytes_to_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Decodes an exact lowercase/uppercase hex string into fixed 32-byte SHA-256 digest.
pub fn decode_sha256_hex(hex: &str) -> BridgeResult<[u8; 32]> {
    if hex.len() != 64 {
        return Err(BridgeError::InvalidArgument(
            "SHA-256 fingerprint must be 64 hex characters".into(),
        ));
    }
    let mut out = [0u8; 32];
    for (idx, chunk) in hex.as_bytes().chunks_exact(2).enumerate() {
        let hi = from_hex_digit(chunk[0])?;
        let lo = from_hex_digit(chunk[1])?;
        out[idx] = (hi << 4) | lo;
    }
    Ok(out)
}

fn from_hex_digit(b: u8) -> BridgeResult<u8> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(BridgeError::InvalidArgument("invalid hex digit".into())),
    }
}

/// Derives the 6-digit `approval-v2` verification code displayed identically on phone and desktop:
/// `SHA-256("twilight-pair-v2|" + fp.to_lowercase() + "|" + phoneNonce + "|" + serverNonce).readUInt32BE(0) % 1_000_000`
pub fn remote_pairing_code(fingerprint: &str, phone_nonce: &str, server_nonce: &str) -> String {
    let input = format!(
        "twilight-pair-v2|{}|{}|{}",
        fingerprint.to_ascii_lowercase(),
        phone_nonce,
        server_nonce
    );
    let digest = Sha256::digest(input.as_bytes());
    let num = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    format!("{num:06}")
}

/// Constant-time UTF-8 string comparison using `subtle::ConstantTimeEq`.
pub fn constant_time_eq_str(left: &str, right: &str) -> bool {
    let a = left.as_bytes();
    let b = right.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    bool::from(a.ct_eq(b))
}

/// Builds a `rustls::ClientConfig` pinned strictly to a 64-hex SHA-256 certificate DER digest.
pub fn pinned_client_config(expected_fingerprint_hex: &str) -> BridgeResult<Arc<ClientConfig>> {
    let expected = decode_sha256_hex(expected_fingerprint_hex)?;
    let provider = Arc::new(aws_lc_rs::default_provider());
    let verifier = Arc::new(PinnedFingerprintVerifier {
        expected_sha256: expected,
        provider: Arc::clone(&provider),
    });
    let mut cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| BridgeError::Tls(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    cfg.enable_sni = false;
    Ok(Arc::new(cfg))
}

/// Builds a permissive `rustls::ClientConfig` (verifies handshake signatures, ignores CA chain)
/// matching Chromecast `:8009` (`rejectUnauthorized: false`) behavior.
pub fn insecure_lan_client_config() -> BridgeResult<Arc<ClientConfig>> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let verifier = Arc::new(TrustAnyLanCertVerifier {
        provider: Arc::clone(&provider),
    });
    let mut cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| BridgeError::Tls(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    cfg.enable_sni = false;
    Ok(Arc::new(cfg))
}

#[derive(Debug)]
struct PinnedFingerprintVerifier {
    expected_sha256: [u8; 32],
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedFingerprintVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        let actual: [u8; 32] = Sha256::digest(end_entity.as_ref()).into();
        if bool::from(actual.ct_eq(&self.expected_sha256)) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(RustlsError::General(
                "certificate SHA-256 fingerprint mismatch".into(),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[derive(Debug)]
struct TrustAnyLanCertVerifier {
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for TrustAnyLanCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn encode_pem(begin: &str, end: &str, der: &[u8]) -> String {
    let b64 = BASE64_STD.encode(der);
    let mut out = String::with_capacity(begin.len() + end.len() + b64.len() + b64.len() / 64 + 8);
    out.push_str(begin);
    out.push('\n');
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        out.push('\n');
    }
    out.push_str(end);
    out.push('\n');
    out
}

fn decode_pem(pem: &str, begin: &str, end: &str) -> BridgeResult<Vec<u8>> {
    let start = pem
        .find(begin)
        .ok_or_else(|| BridgeError::Tls("missing PEM header".into()))?
        + begin.len();
    let rest = &pem[start..];
    let finish = rest
        .find(end)
        .ok_or_else(|| BridgeError::Tls("missing PEM footer".into()))?;
    let body: String = rest[..finish]
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    BASE64_STD
        .decode(body.as_bytes())
        .map_err(|e| BridgeError::Tls(format!("invalid PEM base64: {e}")))
}

// ---------------------------------------------------------------------------
// Minimal ASN.1 DER X.509 v3 Certificate Encoder (ECDSA P-256 + SHA-256)
// ---------------------------------------------------------------------------

fn encode_tbs_certificate(serial: &[u8], common_name: &str, pubkey_uncompressed: &[u8]) -> Vec<u8> {
    // [0] EXPLICIT Version ::= INTEGER (2 = v3)
    let version = der_tlv(0xa0, &der_tlv(0x02, &[0x02]));
    let serial_tlv = der_tlv(0x02, serial);
    let sig_alg = encode_ecdsa_sha256_alg_id();

    let name = encode_common_name(common_name);

    // GeneralizedTime 2025-01-01 to 2045-01-01
    let not_before = der_tlv(0x18, b"20250101000000Z");
    let not_after = der_tlv(0x18, b"20450101000000Z");
    let validity = der_sequence(&[&not_before, &not_after]);

    // SubjectPublicKeyInfo: ecPublicKey (1.2.840.10045.2.1) + prime256v1 (1.2.840.10045.3.1.7)
    let oid_ec_pub = der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]);
    let oid_p256 = der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]);
    let spki_alg = der_sequence(&[&oid_ec_pub, &oid_p256]);
    let spki_key = der_bit_string(0, pubkey_uncompressed);
    let spki = der_sequence(&[&spki_alg, &spki_key]);

    // X.509 v3 Extensions [3] EXPLICIT SEQUENCE
    let ext_basic = encode_basic_constraints();
    let ext_san = encode_san_extension();
    let ext_seq = der_sequence(&[&ext_basic, &ext_san]);
    let extensions = der_tlv(0xa3, &ext_seq);

    der_sequence(&[
        &version,
        &serial_tlv,
        &sig_alg,
        &name,
        &validity,
        &name,
        &spki,
        &extensions,
    ])
}

fn encode_ecdsa_sha256_alg_id() -> Vec<u8> {
    // 1.2.840.10045.4.3.2
    let oid = der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02]);
    der_sequence(&[&oid])
}

fn encode_common_name(cn: &str) -> Vec<u8> {
    // AttributeTypeAndValue { OID 2.5.4.3, UTF8String(cn) }
    let oid_cn = der_oid(&[0x55, 0x04, 0x03]);
    let value = der_tlv(0x0c, cn.as_bytes());
    let atv = der_sequence(&[&oid_cn, &value]);
    let rdn = der_tlv(0x31, &atv);
    der_sequence(&[&rdn])
}

fn encode_basic_constraints() -> Vec<u8> {
    // OID 2.5.29.19, critical=true, OCTET STRING { SEQUENCE {} }
    let oid = der_oid(&[0x55, 0x1d, 0x13]);
    let critical = der_tlv(0x01, &[0xff]);
    let inner = der_sequence(&[]);
    let octets = der_tlv(0x04, &inner);
    der_sequence(&[&oid, &critical, &octets])
}

fn encode_san_extension() -> Vec<u8> {
    // OID 2.5.29.17 (SubjectAltName)
    let oid = der_oid(&[0x55, 0x1d, 0x11]);
    let dns_localhost = der_tlv(0x82, b"localhost");
    let ip_loopback = der_tlv(0x87, &[127, 0, 0, 1]);
    let san_seq = der_sequence(&[&dns_localhost, &ip_loopback]);
    let octets = der_tlv(0x04, &san_seq);
    der_sequence(&[&oid, &octets])
}

fn der_oid(encoded: &[u8]) -> Vec<u8> {
    der_tlv(0x06, encoded)
}

fn der_bit_string(unused_bits: u8, bytes: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(1 + bytes.len());
    payload.push(unused_bits);
    payload.extend_from_slice(bytes);
    der_tlv(0x03, &payload)
}

fn der_sequence(parts: &[&[u8]]) -> Vec<u8> {
    let total: usize = parts.iter().map(|p| p.len()).sum();
    let mut payload = Vec::with_capacity(total);
    for p in parts {
        payload.extend_from_slice(p);
    }
    der_tlv(0x30, &payload)
}

fn der_tlv(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + value.len());
    out.push(tag);
    encode_der_len(value.len(), &mut out);
    out.extend_from_slice(value);
    out
}

fn encode_der_len(len: usize, out: &mut Vec<u8>) {
    if len < 0x80 {
        out.push(len as u8);
    } else if len <= 0xff {
        out.push(0x81);
        out.push(len as u8);
    } else if len <= 0xffff {
        out.push(0x82);
        out.push((len >> 8) as u8);
        out.push(len as u8);
    } else {
        out.push(0x83);
        out.push((len >> 16) as u8);
        out.push((len >> 8) as u8);
        out.push(len as u8);
    }
}
