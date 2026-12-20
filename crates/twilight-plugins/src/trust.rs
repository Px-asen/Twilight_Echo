//! Marketplace Ed25519 trust verification, canonical JSON signing, index ETag cache,
//! downgrade/entry-fingerprint pinning, and streaming SHA-256 package downloader.

use crate::error::{PluginError, Result};
use crate::manifest::canonicalize_plugin_manifest_paths;
use crate::package::{MAX_PLUGIN_PACKAGE_BYTES, atomic_write_text};
use crate::proxy::{
    ProxyAwareHttpClient, SafeFetchOptions, read_stream_bounded_to_file, validate_remote_url,
};
use crate::types::{
    TwilightPluginIndexCacheFormat, TwilightPluginIndexEntry, TwilightPluginInstallEvidence,
    TwilightPluginSignatureStatus, TwilightPluginVerification, TwilightPluginVerificationLevel,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use chrono::{DateTime, Utc};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use pkcs8::DecodePublicKey;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use spki::EncodePublicKey;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const OFFICIAL_PLUGIN_INDEX_URL: &str = "https://plugins.aaapi.fun/plugins.json";
pub const MAX_PLUGIN_INDEX_BYTES: usize = 1024 * 1024;
pub const INDEX_CACHE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedPublisherKeyRecord {
    pub key_id: String,
    #[serde(default)]
    pub publisher_name: String,
    pub public_key_pem: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedPublishersConfig {
    pub schema_version: u32,
    #[serde(default)]
    pub keys: Vec<TrustedPublisherKeyRecord>,
    #[serde(default)]
    pub revoked_key_ids: Vec<String>,
}

/// Verified publisher key registry supporting key windows, revocation, and Ed25519 SPKI verification.
#[derive(Debug, Clone)]
pub struct TrustedPluginPublisherRegistry {
    keys: BTreeMap<String, LoadedPublisherKey>,
    revoked_key_ids: BTreeSet<String>,
}

#[derive(Debug, Clone)]
struct LoadedPublisherKey {
    record: TrustedPublisherKeyRecord,
    verifying_key: VerifyingKey,
    key_fingerprint_sha256: String,
    not_before: Option<DateTime<Utc>>,
    not_after: Option<DateTime<Utc>>,
}

impl TrustedPluginPublisherRegistry {
    pub fn empty() -> Self {
        Self {
            keys: BTreeMap::new(),
            revoked_key_ids: BTreeSet::new(),
        }
    }

    pub fn from_json_str(json_text: &str) -> Result<Self> {
        let cfg: TrustedPublishersConfig = serde_json::from_str(json_text)?;
        if cfg.schema_version != 1 {
            return Err(PluginError::InvalidInput(format!(
                "unsupported trusted-publishers schemaVersion {}",
                cfg.schema_version
            )));
        }
        Self::from_config(cfg)
    }

    pub fn from_config(cfg: TrustedPublishersConfig) -> Result<Self> {
        let revoked_key_ids: BTreeSet<String> = cfg.revoked_key_ids.into_iter().collect();
        let mut keys = BTreeMap::new();
        for rec in cfg.keys {
            let verifying_key =
                VerifyingKey::from_public_key_pem(&rec.public_key_pem).map_err(|e| {
                    PluginError::Security(format!(
                        "invalid publisher Ed25519 PEM for `{}`: {e}",
                        rec.key_id
                    ))
                })?;
            let key_fingerprint_sha256 = compute_spki_key_id(&verifying_key)?;
            let not_before = rec
                .not_before
                .as_deref()
                .map(|s| {
                    DateTime::parse_from_rfc3339(s)
                        .map(|dt| dt.with_timezone(&Utc))
                        .map_err(|e| {
                            PluginError::InvalidInput(format!("invalid notBefore `{s}`: {e}"))
                        })
                })
                .transpose()?;
            let not_after = rec
                .not_after
                .as_deref()
                .map(|s| {
                    DateTime::parse_from_rfc3339(s)
                        .map(|dt| dt.with_timezone(&Utc))
                        .map_err(|e| {
                            PluginError::InvalidInput(format!("invalid notAfter `{s}`: {e}"))
                        })
                })
                .transpose()?;
            keys.insert(
                rec.key_id.clone(),
                LoadedPublisherKey {
                    record: rec,
                    verifying_key,
                    key_fingerprint_sha256,
                    not_before,
                    not_after,
                },
            );
        }
        Ok(Self {
            keys,
            revoked_key_ids,
        })
    }

    /// Verifies a raw index JSON entry against `index_origin` and `now` using Ed25519.
    pub fn verify_raw_entry(
        &self,
        raw_entry: &Value,
        index_origin: &str,
        now: DateTime<Utc>,
    ) -> TwilightPluginVerification {
        let official_origin = origin_of_url(OFFICIAL_PLUGIN_INDEX_URL).unwrap_or_default();
        let official_source = index_origin == official_origin;

        let Some(obj) = raw_entry.as_object() else {
            return build_unverified(
                official_source,
                TwilightPluginSignatureStatus::Malformed,
                None,
                None,
                None,
                "entry is not an object",
            );
        };
        let index_claimed = obj
            .get("verified")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let Some(sig_val) = obj.get("publisherSignature").and_then(Value::as_object) else {
            return build_unverified(
                official_source,
                TwilightPluginSignatureStatus::Missing,
                None,
                None,
                None,
                if index_claimed {
                    "missing publisherSignature"
                } else {
                    "unsigned index entry"
                },
            );
        };

        let alg = sig_val
            .get("algorithm")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !alg.eq_ignore_ascii_case("ed25519") {
            return build_unverified(
                official_source,
                TwilightPluginSignatureStatus::Unsupported,
                None,
                None,
                None,
                format!("unsupported signature algorithm: {alg}"),
            );
        }

        let key_id = sig_val
            .get("keyId")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if key_id.is_empty() {
            return build_unverified(
                official_source,
                TwilightPluginSignatureStatus::Malformed,
                None,
                None,
                None,
                "missing signature keyId",
            );
        }

        if self.revoked_key_ids.contains(key_id) {
            return build_unverified(
                official_source,
                TwilightPluginSignatureStatus::RevokedKey,
                Some(key_id.to_string()),
                None,
                None,
                format!("publisher key `{key_id}` is revoked"),
            );
        }

        let Some(loaded) = self.keys.get(key_id) else {
            return build_unverified(
                official_source,
                TwilightPluginSignatureStatus::UnknownKey,
                Some(key_id.to_string()),
                None,
                None,
                format!("untrusted publisher key `{key_id}`"),
            );
        };

        if let Some(nb) = loaded.not_before
            && now < nb
        {
            return build_unverified(
                official_source,
                TwilightPluginSignatureStatus::KeyNotYetValid,
                Some(key_id.to_string()),
                Some(loaded.record.publisher_name.clone()),
                Some(loaded.key_fingerprint_sha256.clone()),
                format!("publisher key `{key_id}` not valid before {nb}"),
            );
        }
        if let Some(na) = loaded.not_after
            && now > na
        {
            return build_unverified(
                official_source,
                TwilightPluginSignatureStatus::KeyExpired,
                Some(key_id.to_string()),
                Some(loaded.record.publisher_name.clone()),
                Some(loaded.key_fingerprint_sha256.clone()),
                format!("publisher key `{key_id}` expired at {na}"),
            );
        }

        let sig_b64 = sig_val
            .get("value")
            .or_else(|| sig_val.get("signature"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let sig_bytes = match B64.decode(sig_b64) {
            Ok(b) => b,
            Err(e) => {
                return build_unverified(
                    official_source,
                    TwilightPluginSignatureStatus::Malformed,
                    Some(key_id.to_string()),
                    Some(loaded.record.publisher_name.clone()),
                    Some(loaded.key_fingerprint_sha256.clone()),
                    format!("invalid signature base64: {e}"),
                );
            }
        };
        let sig = match Signature::from_slice(&sig_bytes) {
            Ok(s) => s,
            Err(e) => {
                return build_unverified(
                    official_source,
                    TwilightPluginSignatureStatus::Malformed,
                    Some(key_id.to_string()),
                    Some(loaded.record.publisher_name.clone()),
                    Some(loaded.key_fingerprint_sha256.clone()),
                    format!("invalid ed25519 signature bytes: {e}"),
                );
            }
        };

        let payload = match build_signed_entry_payload(raw_entry, index_origin) {
            Ok(p) => p,
            Err(e) => {
                return build_unverified(
                    official_source,
                    TwilightPluginSignatureStatus::Invalid,
                    Some(key_id.to_string()),
                    Some(loaded.record.publisher_name.clone()),
                    Some(loaded.key_fingerprint_sha256.clone()),
                    format!("failed to canonicalize signed payload: {e}"),
                );
            }
        };

        match loaded.verifying_key.verify(payload.as_bytes(), &sig) {
            Ok(()) => TwilightPluginVerification {
                level: if official_source {
                    TwilightPluginVerificationLevel::Official
                } else {
                    TwilightPluginVerificationLevel::PublisherSigned
                },
                official: official_source,
                official_source,
                index_claimed,
                signature_status: TwilightPluginSignatureStatus::Valid,
                key_id: Some(key_id.to_string()),
                publisher: Some(loaded.record.publisher_name.clone()),
                key_fingerprint_sha256: Some(loaded.key_fingerprint_sha256.clone()),
                revalidate_at: loaded.not_after.map(|dt| dt.to_rfc3339()),
                reason: "Ed25519 publisher signature verified".into(),
            },
            Err(_) => build_unverified(
                official_source,
                TwilightPluginSignatureStatus::Invalid,
                Some(key_id.to_string()),
                Some(loaded.record.publisher_name.clone()),
                Some(loaded.key_fingerprint_sha256.clone()),
                "Ed25519 signature mismatch",
            ),
        }
    }
}

fn build_unverified(
    official_source: bool,
    signature_status: TwilightPluginSignatureStatus,
    key_id: Option<String>,
    publisher: Option<String>,
    key_fingerprint_sha256: Option<String>,
    reason: impl Into<String>,
) -> TwilightPluginVerification {
    TwilightPluginVerification {
        level: TwilightPluginVerificationLevel::Unverified,
        official: false,
        official_source,
        index_claimed: false,
        signature_status,
        key_id,
        publisher,
        key_fingerprint_sha256,
        revalidate_at: None,
        reason: reason.into(),
    }
}

pub fn compute_spki_key_id(key: &VerifyingKey) -> Result<String> {
    let spki_doc = key
        .to_public_key_der()
        .map_err(|e| PluginError::Security(format!("failed to encode Ed25519 SPKI DER: {e}")))?;
    Ok(hex_sha256(spki_doc.as_bytes()))
}

/// Canonical deterministic JSON serialization with recursively sorted object keys and zero whitespace.
pub fn canonical_json_stringify(val: &Value) -> String {
    match val {
        Value::Null => "null".into(),
        Value::Bool(b) => if *b { "true" } else { "false" }.into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into()),
        Value::Array(arr) => {
            let items: Vec<String> = arr.iter().map(canonical_json_stringify).collect();
            format!("[{}]", items.join(","))
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut parts = Vec::with_capacity(keys.len());
            for k in keys {
                let k_json = serde_json::to_string(k).unwrap_or_else(|_| "\"\"".into());
                let v_json = canonical_json_stringify(&map[k]);
                parts.push(format!("{k_json}:{v_json}"));
            }
            format!("{{{}}}", parts.join(","))
        }
    }
}

/// Builds the exact Ed25519 signed payload string:
/// `{"entry":<canonical_entry_without_signature>,"indexOrigin":<origin>,"schemaVersion":1}`
pub fn build_signed_entry_payload(raw_entry: &Value, index_origin: &str) -> Result<String> {
    let canonical_entry = strip_entry_for_signing(raw_entry, false)?;
    let mut wrapper = Map::new();
    wrapper.insert("entry".into(), canonical_entry);
    wrapper.insert(
        "indexOrigin".into(),
        Value::String(index_origin.to_string()),
    );
    wrapper.insert("schemaVersion".into(), Value::from(1));
    Ok(canonical_json_stringify(&Value::Object(wrapper)))
}

/// Computes SHA-256 hex fingerprint of an index entry (including `publisherSignature`) for downgrade/pinning.
pub fn compute_index_entry_fingerprint(raw_entry: &Value) -> Result<String> {
    let canonical = strip_entry_for_signing(raw_entry, true)?;
    let s = canonical_json_stringify(&canonical);
    Ok(hex_sha256(s.as_bytes()))
}

fn strip_entry_for_signing(raw_entry: &Value, keep_signature: bool) -> Result<Value> {
    let Some(obj) = raw_entry.as_object() else {
        return Err(PluginError::InvalidInput(
            "plugin index entry must be a JSON object".into(),
        ));
    };
    let mut cleaned = obj.clone();
    cleaned.remove("verification");
    cleaned.remove("installState");
    cleaned.remove("installedVersion");
    if !keep_signature {
        cleaned.remove("publisherSignature");
    }
    let normalized = canonicalize_plugin_manifest_paths(&cleaned)?;
    Ok(Value::Object(normalized))
}

pub fn hex_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedIndexEnvelope {
    pub cache_schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    pub index_origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index_url: Option<String>,
    pub fetched_at: String,
    pub entries: Vec<Value>,
}

/// Verified download receipt produced by `PluginIndexService::download_verified_package`.
#[derive(Debug, Clone)]
pub struct VerifiedDownloadedTep {
    pub file_path: PathBuf,
    pub sha256: String,
    pub entry_fingerprint: String,
    pub size_bytes: u64,
    pub evidence: TwilightPluginInstallEvidence,
}

/// Loads bundled/cached plugin indexes, fetches remote updates safely with ETag + Ed25519,
/// and downloads `.tep` packages with SHA-256 and fingerprint pinning.
pub struct PluginIndexService {
    cache_path: PathBuf,
    bundled_index_path: Option<PathBuf>,
    registry: TrustedPluginPublisherRegistry,
    allow_loopback_http: bool,
}

impl PluginIndexService {
    pub fn new(
        cache_path: impl Into<PathBuf>,
        bundled_index_path: Option<PathBuf>,
        registry: TrustedPluginPublisherRegistry,
    ) -> Self {
        Self {
            cache_path: cache_path.into(),
            bundled_index_path,
            registry,
            allow_loopback_http: false,
        }
    }

    pub fn with_allow_loopback_http(mut self, allow: bool) -> Self {
        self.allow_loopback_http = allow;
        self
    }

    pub fn load_cached_raw_envelope(&self) -> Option<CachedIndexEnvelope> {
        let text = fs::read_to_string(&self.cache_path).ok()?;
        let env: CachedIndexEnvelope = serde_json::from_str(&text).ok()?;
        if env.cache_schema_version != INDEX_CACHE_SCHEMA_VERSION {
            return None;
        }
        Some(env)
    }

    pub fn load_cached_or_bundled(&self) -> Result<(String, Vec<TwilightPluginIndexEntry>)> {
        let (_loaded_from, origin, _fetched_at, raw_entries) =
            self.load_cached_or_bundled_raw()?;
        let entries = self.annotate_entries(&raw_entries, &origin, Utc::now())?;
        Ok((origin, entries))
    }

    /// Loads raw index entries from cache or bundled snapshot along with `(loaded_from, origin, fetched_at)`.
    pub fn load_cached_or_bundled_raw(
        &self,
    ) -> Result<(String, String, Option<String>, Vec<Value>)> {
        let (source, url, fetched, entries) = self.load_index_source()?;
        Ok((source, origin_of_url(&url)?, fetched, entries))
    }

    fn load_index_source(&self) -> Result<(String, String, Option<String>, Vec<Value>)> {
        if let Some(env) = self.load_cached_raw_envelope() {
            let url = env.index_url.unwrap_or_else(|| env.index_origin.clone());
            if origin_of_url(&url)? != env.index_origin {
                return Err(PluginError::Security("cached index origin mismatch".into()));
            }
            return Ok((
                "cache".into(),
                url,
                Some(env.fetched_at),
                env.entries,
            ));
        }
        if let Some(bundled) = &self.bundled_index_path
            && bundled.is_file()
        {
            let text = fs::read_to_string(bundled)?;
            let raw_entries = parse_index_entries_array(&text)?;
            return Ok(("bundled".into(), OFFICIAL_PLUGIN_INDEX_URL.into(), None, raw_entries));
        }
        Ok((
            "bundled".into(),
            OFFICIAL_PLUGIN_INDEX_URL.into(),
            None,
            Vec::new(),
        ))
    }

    /// Finds the raw JSON entry by plugin ID from the active cached or bundled index.
    pub fn find_raw_entry(&self, plugin_id: &str) -> Result<Option<(String, Value)>> {
        self.find_entry_with_index_url(plugin_id)?
            .map(|(url, entry)| Ok((origin_of_url(&url)?, entry)))
            .transpose()
    }

    /// Read the signed entry and its resolution base from the same snapshot.
    pub fn find_entry_with_index_url(&self, plugin_id: &str) -> Result<Option<(String, Value)>> {
        let (_, url, _, raw_entries) = self.load_index_source()?;
        let found = raw_entries
            .into_iter()
            .find(|v| v.get("id").and_then(Value::as_str) == Some(plugin_id));
        Ok(found.map(|v| (url, v)))
    }

    /// Fetches a remote index URL with redirect protection, ETag conditional GET, size limit,
    /// and Ed25519 signature evaluation, persisting an atomic envelope cache.
    pub async fn fetch_remote_index(
        &self,
        http: &ProxyAwareHttpClient,
        index_url: &str,
    ) -> Result<Vec<TwilightPluginIndexEntry>> {
        let validated_url = validate_remote_url(index_url, self.allow_loopback_http)?;
        let origin = origin_of_url(validated_url.as_str())?;
        let cached = self.load_cached_raw_envelope().filter(|env| {
            env.index_origin == origin && env.index_url.as_deref() == Some(validated_url.as_str())
        });

        let mut extra_headers = Vec::new();
        if let Some(env) = &cached
            && let Some(etag) = &env.etag
        {
            extra_headers.push(("If-None-Match".to_string(), etag.clone()));
        }

        let resp = http
            .get_safe(
                validated_url.as_str(),
                &extra_headers,
                SafeFetchOptions {
                    allow_loopback_http: self.allow_loopback_http,
                    max_bytes: MAX_PLUGIN_INDEX_BYTES,
                    max_redirects: 5,
                },
            )
            .await?;

        if resp.status == 304
            && !extra_headers.is_empty()
            && let Some(env) = cached
        {
            return self.annotate_entries(&env.entries, &env.index_origin, Utc::now());
        }
        if !(200..300).contains(&resp.status) {
            return Err(PluginError::Network(format!(
                "plugin index fetch failed with HTTP {}",
                resp.status
            )));
        }

        let text = String::from_utf8(resp.body).map_err(|e| {
            PluginError::InvalidInput(format!("plugin index response is not UTF-8: {e}"))
        })?;
        let raw_entries = parse_index_entries_array(&text)?;
        let entries = self.annotate_entries(&raw_entries, &origin, Utc::now())?;

        let env = CachedIndexEnvelope {
            cache_schema_version: INDEX_CACHE_SCHEMA_VERSION,
            etag: resp.etag,
            index_origin: origin,
            index_url: Some(validated_url.to_string()),
            fetched_at: Utc::now().to_rfc3339(),
            entries: raw_entries,
        };
        atomic_write_text(&self.cache_path, &serde_json::to_string_pretty(&env)?)?;
        Ok(entries)
    }

    pub fn annotate_entries_now(
        &self,
        raw_entries: &[Value],
        index_origin: &str,
    ) -> Result<Vec<TwilightPluginIndexEntry>> {
        self.annotate_entries(raw_entries, index_origin, Utc::now())
    }

    pub fn annotate_entries(
        &self,
        raw_entries: &[Value],
        index_origin: &str,
        now: DateTime<Utc>,
    ) -> Result<Vec<TwilightPluginIndexEntry>> {
        let mut out = Vec::with_capacity(raw_entries.len());
        for raw in raw_entries {
            let verification = self.registry.verify_raw_entry(raw, index_origin, now);
            let mut obj = raw.as_object().cloned().ok_or_else(|| {
                PluginError::InvalidInput("plugin index entry must be a JSON object".into())
            })?;
            obj.insert("verification".into(), serde_json::to_value(&verification)?);
            let entry: TwilightPluginIndexEntry = serde_json::from_value(Value::Object(obj))?;
            out.push(entry);
        }
        Ok(out)
    }

    /// Downloads a `.tep` archive cleanly, verifying publisher trust, entry fingerprint pinning, and exact SHA-256.
    pub async fn download_verified_package(
        &self,
        http: &ProxyAwareHttpClient,
        raw_entry: &Value,
        index_url: &str,
        expected_entry_fingerprint: Option<&str>,
        allow_untrusted: bool,
        dest_file: &Path,
    ) -> Result<VerifiedDownloadedTep> {
        let index_origin = origin_of_url(index_url)?;
        let verification = self
            .registry
            .verify_raw_entry(raw_entry, &index_origin, Utc::now());
        let is_sig_valid = verification.signature_status == TwilightPluginSignatureStatus::Valid;
        if !allow_untrusted && !is_sig_valid {
            return Err(PluginError::Security(format!(
                "refusing untrusted plugin package: {}",
                verification.reason
            )));
        }

        let actual_fp = compute_index_entry_fingerprint(raw_entry)?;
        if let Some(expected_fp) = expected_entry_fingerprint
            && actual_fp != expected_fp
        {
            return Err(PluginError::Security(format!(
                "plugin index entry fingerprint mismatch (expected {expected_fp}, got {actual_fp})"
            )));
        }

        let mut obj = raw_entry.as_object().cloned().ok_or_else(|| {
            PluginError::InvalidInput("plugin index entry must be a JSON object".into())
        })?;
        obj.insert("verification".into(), serde_json::to_value(&verification)?);
        let entry: TwilightPluginIndexEntry = serde_json::from_value(Value::Object(obj))?;

        let expected_sha = entry.checksum_sha256.trim();
        if expected_sha.len() != 64 || !expected_sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(PluginError::Security(format!(
                "missing or malformed checksumSha256 for plugin `{}` (expected 64 hex characters)",
                entry.manifest.id
            )));
        }

        // Resolve only after verifying the unmodified sourceUrl and entry fingerprint.
        let source = entry.source_url.trim();
        if source.is_empty() {
            return Err(PluginError::InvalidInput("empty package sourceUrl".into()));
        }
        let base = validate_remote_url(index_url, self.allow_loopback_http)?;
        let target = base.join(source).map_err(|e| {
            PluginError::InvalidInput(format!("invalid package sourceUrl: {e}"))
        })?;
        let download_url = validate_remote_url(target.as_str(), self.allow_loopback_http)?;

        if let Some(parent) = dest_file.parent() {
            fs::create_dir_all(parent)?;
        }
        let stream_resp = http
            .open_safe_stream(
                download_url.as_str(),
                SafeFetchOptions {
                    allow_loopback_http: self.allow_loopback_http,
                    max_bytes: MAX_PLUGIN_PACKAGE_BYTES as usize,
                    max_redirects: 5,
                },
            )
            .await?;

        let (written, sha256) =
            read_stream_bounded_to_file(stream_resp, dest_file, MAX_PLUGIN_PACKAGE_BYTES).await?;

        if !sha256.eq_ignore_ascii_case(expected_sha) {
            let _ = fs::remove_file(dest_file);
            return Err(PluginError::Security(format!(
                "downloaded .tep SHA-256 mismatch: expected {expected_sha}, got {sha256}"
            )));
        }
        let checksum_verified = true;

        Ok(VerifiedDownloadedTep {
            file_path: dest_file.to_path_buf(),
            sha256: sha256.clone(),
            entry_fingerprint: actual_fp,
            size_bytes: written,
            evidence: TwilightPluginInstallEvidence {
                source_label: if verification.official {
                    "official-index".into()
                } else {
                    "marketplace-index".into()
                },
                index_source_url: Some(index_url.to_string()),
                configured_index_url: Some(index_url.to_string()),
                loaded_from: "remote".into(),
                fetched_at: Some(Utc::now().to_rfc3339()),
                expires_at: None,
                stale: false,
                expired: false,
                origin_verified: verification.official_source,
                cache_format: Some(TwilightPluginIndexCacheFormat::EnvelopeV1),
                expected_package_sha256: (!expected_sha.is_empty())
                    .then(|| expected_sha.to_string()),
                package_sha256: Some(sha256),
                checksum_verified,
                manifest_verified: is_sig_valid,
                verification: Some(verification),
            },
        })
    }
}

pub fn origin_of_url(raw: &str) -> Result<String> {
    let url = url::Url::parse(raw)
        .map_err(|e| PluginError::InvalidInput(format!("invalid URL `{raw}`: {e}")))?;
    let host = url
        .host_str()
        .ok_or_else(|| PluginError::InvalidInput(format!("URL missing host: {raw}")))?;
    let port_part = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    Ok(format!("{}://{host}{port_part}", url.scheme()))
}

fn parse_index_entries_array(json_text: &str) -> Result<Vec<Value>> {
    let val: Value = serde_json::from_str(json_text)?;
    if let Some(arr) = val.as_array() {
        return Ok(arr.clone());
    }
    if let Some(arr) = val
        .as_object()
        .and_then(|o| o.get("plugins"))
        .and_then(Value::as_array)
    {
        return Ok(arr.clone());
    }
    Err(PluginError::InvalidInput(
        "plugin index JSON must be an array or `{ \"plugins\": [...] }`".into(),
    ))
}
