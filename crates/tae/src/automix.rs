//! Twilight AutoMix 8-stage pipeline coordinator, persistent window cache,
//! Demucs stem runtime/probe/service, and verified ZIP stem pack installer.

use crate::analysis::{
    AnalysisOutput, AnalysisPoolConfig, AnalysisPriority, AnalysisTask, AudioAnalysisPool,
};
use crate::error::{TaeError, TaeResult};
use crate::ffi::{AutoMixCancel, Engine};
use crate::types::{
    AutoMixFeatures, AutoMixMode, AutoMixSelection, AutoMixSourceIdentity, PlaybackInfo, QueueItem,
};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Streaming buffer size (`256 KiB`) mandated for `model.lock.json` and stem material SHA-256 verification.
pub const STEM_HASH_BUFFER_BYTES: usize = 256 * 1024;
/// Maximum LRU entries for [`AutoMixWindowCache`] / [`TwilightAutoMixWindowCache`].
pub const AUTOMIX_WINDOW_CACHE_CAPACITY: usize = 128;
/// Maximum serialized byte budget (`16 MiB`) for `twilight-automix-windows.json`.
pub const AUTOMIX_WINDOW_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;
/// Default commit safety margin before transition start (`2.0 s`).
pub const AUTOMIX_COMMIT_MARGIN_SECONDS: f64 = 2.0;
/// Extra selection headroom above [`AUTOMIX_COMMIT_MARGIN_SECONDS`] so bind/prepare/decode
/// completes before native `renderedFrames_ + 2.0s` rejects the selected boundary.
const AUTOMIX_SELECTION_LEAD_SECONDS: f64 = 1.5;

pub const TWILIGHT_AUTOMIX_RULE_VERSION: &str = "twilight-rules-5";
pub const TWILIGHT_AUTOMIX_MATERIAL_VERSION: u32 = 2;
pub const TWILIGHT_AUTOMIX_STEM_ARRANGEMENT_VERSION: &str = "twilight-stem-arrangement-1";
pub const TWILIGHT_AUTOMIX_MODEL_VERSION: &str = "twilight-automix-native-1:a01d39a2185f64e2da422fc6251dd93785f8bb90ba91a50087049e42d8b04fec:2f80a111ab1af443c8657406fd543d700b068b938e6638a26f5ec0f6ee5aa1df";

pub const STEM_MODEL_VERSION: &str = "demucs-4.0.1:955717e8";
pub const STEM_CHECKPOINT_SHA256: &str =
    "8726e21a993978c7ba086d3872e7608d7d5bfca646ca4aca459ffda844faa8b4";
pub const STEM_MODEL_REL_PATH: &str = "models/955717e8-8726e21a.th";

const COVERAGE_EPSILON: f64 = 1.0 / 16000.0 + 1e-9;
const TRAILING_FRAME_BUDGET: f64 = 1.0 / 50.0 + COVERAGE_EPSILON;
const STEM_PROBE_TIMEOUT: Duration = Duration::from_secs(60);
const STEM_MAX_PROBE_STDOUT: usize = 64 * 1024;
const STEM_MAX_RESULT_JSON: usize = 64 * 1024;
const STEM_ZIP_MAX_FILES: usize = 30_000;
const STEM_ZIP_MAX_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const STEM_ZIP_MAX_ENTRY_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const STEM_ZIP_MAX_METADATA_BYTES: u64 = 4 * 1024 * 1024;
const STEM_DISK_RESERVE_BYTES: u64 = 256 * 1024 * 1024;
const STEM_LZMA_TIMEOUT: Duration = Duration::from_secs(5 * 60);

static MATERIAL_SEQ: AtomicU64 = AtomicU64::new(1);

fn now_epoch_ms_u64() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn is_64_lower_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_24_or_64_lower_hex(s: &str) -> bool {
    (s.len() == 24 || s.len() == 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_valid_model_version(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("twilight-automix-native-1:") else {
        return false;
    };
    let Some((a, b)) = rest.split_once(':') else {
        return false;
    };
    is_64_lower_hex(a) && is_64_lower_hex(b)
}

fn sha256_hex_bytes(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    hex_lower(&digest)
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn default_parameters_sha256() -> String {
    let input = format!(
        "twilight-native-v2:50fps:30s:stereo-energy-downmix:onset-bands:{TWILIGHT_AUTOMIX_RULE_VERSION}"
    );
    sha256_hex_bytes(input.as_bytes())
}

fn generate_uuid_v4_string() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = MATERIAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = u128::from(std::process::id());
    let seed = format!("{nanos}:{pid}:{seq}");
    let hash = Sha256::digest(seed.as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&hash[..16]);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15]
    )
}

/// Maps `(phase, reason, strategy)` to canonical i18n keys matching Electron `autoMixStatusKeys`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoMixStatusKeys {
    pub phase: String,
    pub reason: String,
    pub strategy: Option<String>,
}

#[must_use]
pub fn auto_mix_status_keys(phase: &str, reason: &str, strategy: &str) -> AutoMixStatusKeys {
    let normalized_phase = match phase {
        "off" | "preparing" | "ready" | "mixing" | "completed" | "degraded" => phase,
        _ => "degraded",
    };
    let waiting = matches!(
        reason,
        "host_cancelled" | "manual_skip" | "seek" | "stopped" | "new_preparation"
    ) || reason.ends_with("_changed");

    let reason_group = if reason == "retrying" {
        "retrying"
    } else if waiting {
        "waiting"
    } else if reason == "low_beat_confidence" || reason == "missing_boundary_beats" {
        "beats"
    } else if reason == "tempo_outside_mode_limit" {
        "tempo"
    } else if reason == "no_safe_boundary_candidate" {
        "boundary"
    } else if reason == "continuous_album_gapless" {
        "gapless"
    } else if reason.starts_with("manual_transport")
        || reason.starts_with("cue_pregap")
        || reason.starts_with("pcm_path")
    {
        "transport"
    } else if reason.contains("range") || reason.contains("timeline") {
        "range"
    } else if reason.contains("timeout") || reason.contains("missed_boundary") {
        "timeout"
    } else if reason.contains("source") || reason.contains("identity") {
        "source"
    } else if reason.contains("cache") {
        "cache"
    } else if reason.contains("decode")
        || reason.contains("continuation")
        || reason.contains("decoded")
    {
        "decode"
    } else if reason.contains("model") || reason.contains("asset") {
        "model"
    } else if reason.contains("worker") || reason.contains("service") {
        "service"
    } else if reason.contains("memory_budget")
        || reason.contains("short_track")
        || reason.contains("silent_track")
    {
        "unsuitable"
    } else if reason.contains("analysis") {
        "analysis"
    } else {
        "failed"
    };

    let strategy_key = if matches!(normalized_phase, "ready" | "mixing" | "completed")
        && matches!(
            strategy,
            "beat-aligned" | "content-boundary" | "tail-overlap" | "release-boundary"
        ) {
        Some(format!("automix.strategy.{strategy}"))
    } else {
        None
    };

    AutoMixStatusKeys {
        phase: format!("automix.phase.{normalized_phase}"),
        reason: if reason.is_empty() {
            String::new()
        } else {
            format!("automix.reason.{reason_group}")
        },
        strategy: strategy_key,
    }
}

// =========================================================================
// Persistent Window Cache (`twilight-automix-windows.json`)
// =========================================================================

/// Window identity matching Electron `TwilightAutoMixWindowIdentity`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightAutoMixWindowIdentity {
    pub source_identity: String,
    pub source_start_seconds: f64,
    pub source_end_seconds: f64,
    pub model_version: String,
    pub parameters_sha256: String,
    pub window_start_seconds: f64,
    pub window_end_seconds: f64,
}

fn valid_window_identity(i: &TwilightAutoMixWindowIdentity) -> bool {
    is_64_lower_hex(&i.source_identity)
        && is_64_lower_hex(&i.parameters_sha256)
        && is_valid_model_version(&i.model_version)
        && i.source_start_seconds.is_finite()
        && i.source_end_seconds.is_finite()
        && i.window_start_seconds.is_finite()
        && i.window_end_seconds.is_finite()
        && i.source_start_seconds >= 0.0
        && i.source_end_seconds > i.source_start_seconds
        && i.source_end_seconds <= 604_800.0
        && i.window_start_seconds >= 0.0
        && i.window_end_seconds > i.window_start_seconds
        && i.window_end_seconds <= (i.source_end_seconds - i.source_start_seconds) + COVERAGE_EPSILON
        && i.window_end_seconds - i.window_start_seconds <= 30.001
}

fn js_json_number(v: f64) -> Value {
    if v == 0.0 {
        Value::from(0u64)
    } else if v.is_finite() && v > 0.0 && v <= (i64::MAX as f64) && v.fract() == 0.0 {
        Value::from(v as u64)
    } else {
        json!(v)
    }
}

/// Computes canonical SHA-256 cache key for a 30s AutoMix analysis window.
pub fn twilight_automix_window_key(i: &TwilightAutoMixWindowIdentity) -> TaeResult<String> {
    if !valid_window_identity(i) {
        return Err(TaeError::InvalidArgument);
    }
    let arr = json!([
        i.source_identity,
        js_json_number(i.source_start_seconds),
        js_json_number(i.source_end_seconds),
        i.model_version,
        i.parameters_sha256,
        js_json_number(i.window_start_seconds),
        js_json_number(i.window_end_seconds),
    ]);
    Ok(sha256_hex_bytes(arr.to_string().as_bytes()))
}

fn window_matches_exact(i: &TwilightAutoMixWindowIdentity, f: &AutoMixFeatures) -> bool {
    if !f.ok || f.algorithm != "Twilight AutoMix" {
        return false;
    }
    let c = &f.coverage;
    let duration = i.source_end_seconds - i.source_start_seconds;
    f.source_identity == i.source_identity
        && f.model_version == i.model_version
        && (c.duration_seconds - duration).abs() <= COVERAGE_EPSILON
        && (c.start_seconds - i.window_start_seconds).abs() <= COVERAGE_EPSILON
        && (c.end_seconds - i.window_end_seconds).abs() <= COVERAGE_EPSILON
}

fn window_matches_decoded_tail(i: &TwilightAutoMixWindowIdentity, f: &AutoMixFeatures) -> bool {
    if !f.ok {
        return false;
    }
    let duration = i.source_end_seconds - i.source_start_seconds;
    let deficit = i.window_end_seconds - f.coverage.end_seconds;
    (i.window_end_seconds - duration).abs() <= COVERAGE_EPSILON
        && deficit > 0.0
        && deficit <= TRAILING_FRAME_BUDGET
        && !f.coverage.complete
        && window_matches_exact(
            &TwilightAutoMixWindowIdentity {
                window_end_seconds: f.coverage.end_seconds,
                ..i.clone()
            },
            f,
        )
}

/// Returns true if `features` safely satisfies `identity` (exact or partial tail coverage).
#[must_use]
pub fn is_twilight_automix_window_result(
    identity: &TwilightAutoMixWindowIdentity,
    features: &AutoMixFeatures,
) -> bool {
    window_matches_exact(identity, features) || window_matches_decoded_tail(identity, features)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedWindowEntry {
    identity: TwilightAutoMixWindowIdentity,
    features: AutoMixFeatures,
    written_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PersistedWindowCacheFile {
    version: u32,
    entries: HashMap<String, PersistedWindowEntry>,
}

/// Persistent bounded LRU window cache (`twilight-automix-windows.json`, max 128 entries / 16 MiB).
pub struct TwilightAutoMixWindowCache {
    path: Option<PathBuf>,
    limit: usize,
    entries: HashMap<String, PersistedWindowEntry>,
}

impl Default for TwilightAutoMixWindowCache {
    fn default() -> Self {
        Self::in_memory(AUTOMIX_WINDOW_CACHE_CAPACITY)
    }
}

impl TwilightAutoMixWindowCache {
    /// Creates an in-memory window cache bounded to `limit` (`1..=128`).
    #[must_use]
    pub fn in_memory(limit: usize) -> Self {
        Self {
            path: None,
            limit: limit.clamp(1, AUTOMIX_WINDOW_CACHE_CAPACITY),
            entries: HashMap::new(),
        }
    }

    /// Creates or loads a persistent window cache backed by `path` (`twilight-automix-windows.json`).
    pub fn with_path(path: impl Into<PathBuf>, limit: usize) -> Self {
        let p = path.into();
        let limit = limit.clamp(1, AUTOMIX_WINDOW_CACHE_CAPACITY);
        let entries = Self::read_from_disk(&p, limit);
        Self {
            path: Some(p),
            limit,
            entries,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, identity: &TwilightAutoMixWindowIdentity) -> TaeResult<Option<AutoMixFeatures>> {
        let key = twilight_automix_window_key(identity)?;
        if let Some(entry) = self.entries.get(&key)
            && window_matches_exact(identity, &entry.features)
        {
            return Ok(Some(entry.features.clone()));
        }
        let partial = self
            .entries
            .values()
            .filter(|cand| {
                cand.identity.source_identity == identity.source_identity
                    && cand.identity.source_start_seconds == identity.source_start_seconds
                    && cand.identity.source_end_seconds == identity.source_end_seconds
                    && cand.identity.parameters_sha256 == identity.parameters_sha256
                    && cand.identity.model_version == identity.model_version
                    && cand.identity.window_start_seconds == identity.window_start_seconds
                    && window_matches_decoded_tail(identity, &cand.features)
            })
            .max_by(|a, b| {
                a.features
                    .coverage
                    .end_seconds
                    .total_cmp(&b.features.coverage.end_seconds)
            });
        Ok(partial.map(|p| p.features.clone()))
    }

    pub fn set(
        &mut self,
        identity: &TwilightAutoMixWindowIdentity,
        features: &AutoMixFeatures,
    ) -> TaeResult<()> {
        twilight_automix_window_key(identity)?;
        let actual_identity = if window_matches_decoded_tail(identity, features) {
            TwilightAutoMixWindowIdentity {
                window_end_seconds: features.coverage.end_seconds,
                ..identity.clone()
            }
        } else {
            identity.clone()
        };
        if !window_matches_exact(&actual_identity, features) {
            return Err(TaeError::EngineOperation(
                "AutoMix analysis does not cover its cache window".into(),
            ));
        }
        let key = twilight_automix_window_key(&actual_identity)?;
        let new_entry = PersistedWindowEntry {
            identity: actual_identity,
            features: features.clone(),
            written_at: now_epoch_ms_u64(),
        };
        let single_payload = serde_json::to_vec(&PersistedWindowCacheFile {
            version: 1,
            entries: HashMap::from([(key.clone(), new_entry.clone())]),
        })?;
        if single_payload.len() > AUTOMIX_WINDOW_CACHE_MAX_BYTES {
            return Err(TaeError::EngineOperation(
                "AutoMix cache budget exceeded".into(),
            ));
        }
        let mut staged = self.entries.clone();
        staged.insert(key, new_entry);
        let payload = Self::evict_and_serialize_map(&mut staged, self.limit)?;
        if let Some(path) = &self.path {
            write_atomic_bytes(path, &payload)?;
        }
        self.entries = staged;
        Ok(())
    }

    pub fn clear(&mut self) -> TaeResult<()> {
        self.entries.clear();
        if let Some(path) = &self.path {
            let _ = fs::remove_file(path);
        }
        Ok(())
    }

    fn evict_and_serialize_map(
        entries: &mut HashMap<String, PersistedWindowEntry>,
        limit: usize,
    ) -> TaeResult<Vec<u8>> {
        let mut ordered: Vec<(u64, String)> = entries
            .iter()
            .map(|(k, v)| (v.written_at, k.clone()))
            .collect();
        ordered.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut idx = 0usize;
        while entries.len() > limit && idx < ordered.len() {
            entries.remove(&ordered[idx].1);
            idx += 1;
        }
        let mut payload = serde_json::to_vec(&PersistedWindowCacheFile {
            version: 1,
            entries: entries.clone(),
        })?;
        while payload.len() > AUTOMIX_WINDOW_CACHE_MAX_BYTES
            && entries.len() > 1
            && idx < ordered.len()
        {
            entries.remove(&ordered[idx].1);
            idx += 1;
            payload = serde_json::to_vec(&PersistedWindowCacheFile {
                version: 1,
                entries: entries.clone(),
            })?;
        }
        if payload.len() > AUTOMIX_WINDOW_CACHE_MAX_BYTES {
            return Err(TaeError::EngineOperation(
                "AutoMix cache budget exceeded".into(),
            ));
        }
        Ok(payload)
    }

    fn read_from_disk(path: &Path, limit: usize) -> HashMap<String, PersistedWindowEntry> {
        let Ok(meta) = fs::metadata(path) else {
            return HashMap::new();
        };
        if meta.len() as usize > AUTOMIX_WINDOW_CACHE_MAX_BYTES {
            return HashMap::new();
        }
        let Ok(raw) = fs::read_to_string(path) else {
            return HashMap::new();
        };
        let Ok(parsed) = serde_json::from_str::<PersistedWindowCacheFile>(&raw) else {
            return HashMap::new();
        };
        if parsed.version != 1 {
            return HashMap::new();
        }
        let mut out = HashMap::new();
        for (key, entry) in parsed.entries.into_iter().take(limit) {
            if valid_window_identity(&entry.identity)
                && twilight_automix_window_key(&entry.identity).ok().as_deref() == Some(key.as_str())
                && window_matches_exact(&entry.identity, &entry.features)
            {
                out.insert(key, entry);
            }
        }
        out
    }
}

fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> TaeResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!(
        "tmp.{}.{}",
        std::process::id(),
        MATERIAL_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    if let Err(err) = fs::rename(&tmp, path) {
        if path.exists() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path)?;
        } else {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
        }
    }
    Ok(())
}

/// Entry stored in legacy [`AutoMixWindowCache`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixWindowCacheEntry {
    pub track_key: String,
    pub features: AutoMixFeatures,
    #[serde(default)]
    pub updated_at_epoch_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WindowCachePersisted {
    version: u32,
    entries: Vec<AutoMixWindowCacheEntry>,
}

/// Legacy bounded in-memory LRU cache preserved for direct callers.
pub struct AutoMixWindowCache {
    capacity: usize,
    entries: HashMap<String, AutoMixWindowCacheEntry>,
    order: VecDeque<String>,
}

impl Default for AutoMixWindowCache {
    fn default() -> Self {
        Self::new(AUTOMIX_WINDOW_CACHE_CAPACITY)
    }
}

impl AutoMixWindowCache {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.clamp(1, AUTOMIX_WINDOW_CACHE_CAPACITY),
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&mut self, track_key: &str) -> Option<&AutoMixFeatures> {
        if !self.entries.contains_key(track_key) {
            return None;
        }
        self.touch(track_key);
        self.entries.get(track_key).map(|e| &e.features)
    }

    pub fn put(&mut self, track_key: impl Into<String>, features: AutoMixFeatures) {
        if !features.available && !features.ok {
            return;
        }
        let key = track_key.into();
        let entry = AutoMixWindowCacheEntry {
            track_key: key.clone(),
            features,
            updated_at_epoch_ms: now_epoch_ms_u64(),
        };
        if self.entries.contains_key(&key) {
            self.entries.insert(key.clone(), entry);
            self.touch(&key);
            return;
        }
        while self.entries.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.entries.insert(key.clone(), entry);
        self.order.push_back(key);
    }

    pub fn export_json(&self) -> TaeResult<String> {
        let entries: Vec<AutoMixWindowCacheEntry> = self
            .order
            .iter()
            .filter_map(|k| self.entries.get(k).cloned())
            .collect();
        Ok(serde_json::to_string(&WindowCachePersisted {
            version: 1,
            entries,
        })?)
    }

    pub fn import_json(&mut self, json: &str) -> TaeResult<usize> {
        let parsed: WindowCachePersisted = serde_json::from_str(json)?;
        if parsed.version != 1 {
            return Ok(0);
        }
        let mut count = 0;
        for entry in parsed.entries {
            if entry.features.available || entry.features.ok {
                self.put(entry.track_key, entry.features);
                count += 1;
            }
        }
        Ok(count)
    }

    fn touch(&mut self, key: &str) {
        self.order.retain(|k| k != key);
        self.order.push_back(key.to_string());
    }
}

/// Computes 30-second boundary analysis window starts (`autoMixBoundaryStarts` in Electron).
/// `deck == 0` is outgoing (tail), `deck == 1` is incoming (head).
#[must_use]
pub fn auto_mix_boundary_starts(duration: f64, mode: AutoMixMode, deck: usize) -> Vec<f64> {
    if !duration.is_finite() || duration <= 0.0 {
        return vec![0.0];
    }
    if mode != AutoMixMode::AiDJ {
        return vec![if deck != 0 {
            0.0
        } else {
            (duration - 30.0).max(0.0)
        }];
    }
    let from = if deck != 0 {
        0.0
    } else {
        (duration - 100.0).max(0.0)
    };
    let to = if deck != 0 {
        duration.min(60.0)
    } else {
        duration
    };
    let mut starts = Vec::new();
    let mut start = from;
    while start < to {
        let bounded = from.max(start.min(to - 30.0));
        if !starts.iter().any(|s: &f64| (*s - bounded).abs() <= 1e-9) {
            starts.push(bounded);
        }
        if bounded + 30.0 >= to {
            break;
        }
        start += 25.0;
    }
    let first = if deck != 0 {
        0.0
    } else {
        (duration - 30.0).max(0.0)
    };
    let mut rest: Vec<f64> = starts
        .into_iter()
        .filter(|s| (*s - first).abs() > 0.0001)
        .collect();
    rest.sort_by(|a, b| a.total_cmp(b));
    let mut ordered = Vec::with_capacity(1 + rest.len());
    ordered.push(first);
    ordered.extend(rest);
    ordered
}

/// Computes remaining milliseconds until track boundary trigger for proactive AutoMix preparation.
#[must_use]
pub fn auto_mix_remaining_ms(
    playback: &PlaybackInfo,
    lookahead_ms: f64,
    selection: Option<&AutoMixSelection>,
) -> Option<f64> {
    let duration_ms = playback.duration_ms();
    if duration_ms <= 0.0 || playback.upcoming_queue_index < 0 {
        return None;
    }
    let exit_seconds = selection
        .filter(|s| s.current_start_seconds > 0.0 || s.current_exit_seconds > 0.0)
        .map(|s| {
            if s.current_start_seconds > 0.0 {
                s.current_start_seconds
            } else {
                s.current_exit_seconds
            }
        });
    let exit_ms = exit_seconds.map_or(duration_ms, |s| s * 1000.0);
    let remaining_ms = exit_ms - playback.position_ms();
    if remaining_ms >= 0.0 && remaining_ms <= lookahead_ms {
        Some(remaining_ms)
    } else {
        None
    }
}

// =========================================================================
// AutoMix Coordinator (`TwilightAutoMixCoordinator`)
// =========================================================================

pub type AutoMixStateCallback = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// Diagnostic record emitted by [`TwilightAutoMixCoordinator`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixDiagnosticEntry {
    pub stage: String,
    pub outcome: String,
    pub reason: String,
    pub elapsed_ms: u64,
    pub attempt: u32,
}

/// Context passed into [`TwilightAutoMixCoordinator::prepare_context`].
#[derive(Debug, Clone)]
pub struct AutoMixPrepareContext {
    pub mode: AutoMixMode,
    pub current: QueueItem,
    pub next: QueueItem,
    pub playback: PlaybackInfo,
    pub allow_stem_enhancement: bool,
    pub allow_source_uris: bool,
    pub background_analysis: bool,
}

/// Complete output of the AutoMix preparation pipeline.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoMixPipelineOutcome {
    pub current_identity: AutoMixSourceIdentity,
    pub next_identity: AutoMixSourceIdentity,
    pub current_features: AutoMixFeatures,
    pub next_features: AutoMixFeatures,
    pub selection: AutoMixSelection,
    pub bridge_bound: bool,
    pub bridge_response: Value,
    pub plan_id: u64,
    pub stem_enhanced: bool,
    pub diagnostics: Vec<AutoMixDiagnosticEntry>,
}

const TRANSIENT_REASONS: &[&str] = &[
    "preparation_worker_busy",
    "preparation_worker_unavailable",
    "analysis_service_unavailable",
    "analysis_worker_exited",
    "analysis_service_restarting",
    "next_source_not_ready",
    "retired_preparation_budget",
    "analysis_queue_full",
    "audio_service_busy",
    "audio_service_unavailable",
];

fn normalize_reason_token(err: &TaeError, stage: &str) -> String {
    if stage=="partial_commit"{return "group_partial_commit".into();}
    let raw = match err {
        TaeError::Cancelled => return "analysis_cancelled".into(),
        TaeError::EngineOperation(s) => s.trim().to_string(),
        TaeError::Native { detail, .. } => detail.trim().to_string(),
        _ => String::new(),
    };
    if !raw.is_empty()
        && raw.len() <= 80
        && raw.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        return raw;
    }
    let lower = raw.to_ascii_lowercase();
    if lower.contains("busy") {
        return "audio_service_busy".into();
    }
    if lower.contains("timeout") {
        return "analysis_timeout".into();
    }
    match stage {
        "source" => "source_resolution_failed".into(),
        "analysis" => "analysis_failed".into(),
        "selection" => "candidate_selection_failed".into(),
        "submit" => "native_submit_rejected".into(),
        _ => "native_preparation_failed".into(),
    }
}

fn is_non_file_uri(source: &str) -> bool {
    let bytes = source.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let Some(colon) = source.find(':') else {
        return false;
    };
    if colon == 0 {
        return false;
    }
    // Windows drive path (`C:\` or `C:/`)
    if colon == 1
        && bytes[0].is_ascii_alphabetic()
        && matches!(bytes.get(2), Some(b'\\' | b'/'))
    {
        return false;
    }
    let scheme = &source[..colon];
    scheme
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
}

fn track_range_seconds(item: &QueueItem, fallback_duration: f64) -> TaeResult<(f64, f64)> {
    let start = item
        .cue_start_seconds
        .or_else(|| item.cue_range.as_ref().map(|r| r.start_ms as f64 / 1000.0))
        .unwrap_or(0.0);
    let end = item
        .cue_end_seconds
        .or_else(|| {
            item.cue_range
                .as_ref()
                .and_then(|r| r.end_ms.map(|ms| ms as f64 / 1000.0))
        })
        .unwrap_or(fallback_duration);
    let virtual_pregap = item.cue_virtual_pregap_seconds.unwrap_or(0.0);
    if !start.is_finite()
        || !end.is_finite()
        || start < 0.0
        || end <= start
        || end > 604_800.0
        || virtual_pregap > 0.0
    {
        return Err(TaeError::EngineOperation("unsupported_source_range".into()));
    }
    Ok((start, end))
}

fn strip_stem_material_fields(map: &mut serde_json::Map<String, Value>) {
    map.remove("stemMaterials");
    map.remove("stems");
}

fn build_follower_prepare_request(
    leader_request: &serde_json::Map<String, Value>,
    follower_selection_id: u64,
    follower_material: Option<&Value>,
) -> serde_json::Map<String, Value> {
    let mut r = leader_request.clone();
    r.remove("materialDirectory");
    strip_stem_material_fields(&mut r);
    r.insert("selectionId".into(), json!(follower_selection_id));
    if let Some(obj) = follower_material.and_then(Value::as_object) {
        for (k, v) in obj {
            r.insert(k.clone(), v.clone());
        }
    }
    r
}

struct ActiveJobState {
    revision: u64,
    cancel_flag: Arc<AtomicBool>,
    cancel_token: Arc<AutoMixCancel>,
}

/// Coordinates the 8-stage Twilight AutoMix pipeline (`source -> analysis -> cache -> selection -> stems -> prepare -> decode -> submit`).
pub struct TwilightAutoMixCoordinator {
    engine: Engine,
    pool: Arc<AudioAnalysisPool>,
    window_cache: Arc<Mutex<TwilightAutoMixWindowCache>>,
    legacy_cache: Mutex<AutoMixWindowCache>,
    stem_service: Option<Arc<AutoMixStemService>>,
    revision: AtomicU64,
    active_job: Mutex<Option<ActiveJobState>>,
    background_cancel: Mutex<Option<Arc<AtomicBool>>>,
    submitted_plan_id: AtomicU64,
}

impl TwilightAutoMixCoordinator {
    /// Creates a coordinator with an owned analysis pool and optional stem separation service.
    #[must_use]
    pub fn new(
        engine: Engine,
        pool: Arc<AudioAnalysisPool>,
        stem_service: Option<Arc<AutoMixStemService>>,
    ) -> Self {
        Self::with_window_cache(
            engine,
            pool,
            stem_service,
            Arc::new(Mutex::new(TwilightAutoMixWindowCache::default())),
        )
    }

    /// Creates a coordinator with an explicit persistent [`TwilightAutoMixWindowCache`].
    #[must_use]
    pub fn with_window_cache(
        engine: Engine,
        pool: Arc<AudioAnalysisPool>,
        stem_service: Option<Arc<AutoMixStemService>>,
        window_cache: Arc<Mutex<TwilightAutoMixWindowCache>>,
    ) -> Self {
        Self {
            engine,
            pool,
            window_cache,
            legacy_cache: Mutex::new(AutoMixWindowCache::default()),
            stem_service,
            revision: AtomicU64::new(0),
            active_job: Mutex::new(None),
            background_cancel: Mutex::new(None),
            submitted_plan_id: AtomicU64::new(0),
        }
    }

    /// Creates a coordinator backed by its own compact [`AudioAnalysisPool`].
    #[must_use]
    pub fn with_default_pool(engine: Engine) -> Self {
        let pool = Arc::new(AudioAnalysisPool::new(AnalysisPoolConfig {
            max_workers: 2,
            ..Default::default()
        }));
        Self::new(engine, pool, None)
    }

    /// Exposes the bound [`TwilightAutoMixWindowCache`].
    #[must_use]
    pub fn window_cache(&self) -> &Arc<Mutex<TwilightAutoMixWindowCache>> {
        &self.window_cache
    }

    /// Returns the last submitted native AutoMix plan ID (`0` if none active).
    #[must_use]
    pub fn submitted_plan_id(&self) -> u64 {
        self.submitted_plan_id.load(Ordering::Acquire)
    }

    /// Cancels any in-flight AutoMix analysis, stem worker, background warming, and native transition plan.
    pub fn cancel_active(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
        if let Some(bg) = self.background_cancel.lock().take() {
            bg.store(true, Ordering::Release);
        }
        if let Some(job) = self.active_job.lock().take() {
            job.cancel_flag.store(true, Ordering::Release);
            job.cancel_token.cancel();
        }
        self.submitted_plan_id.store(0, Ordering::Release);
        let _ = self.engine.cancel_native_automix();
    }

    /// Executes the full AutoMix preparation pipeline for `current` -> `next`.
    pub fn prepare_transition(
        &self,
        mode: AutoMixMode,
        current: &QueueItem,
        next: &QueueItem,
        allow_stem_enhancement: bool,
    ) -> TaeResult<AutoMixPipelineOutcome> {
        let playback = self.engine.playback_info().unwrap_or_default();
        let ctx = AutoMixPrepareContext {
            mode,
            current: current.clone(),
            next: next.clone(),
            playback,
            allow_stem_enhancement,
            allow_source_uris: false,
            background_analysis: false,
        };
        self.prepare_context(&ctx, None, None)
    }

    /// Executes the full 8-stage AutoMix pipeline with explicit context, state callback, and external cancel flag.
    pub fn prepare_context(
        &self,
        ctx: &AutoMixPrepareContext,
        on_state: Option<AutoMixStateCallback>,
        external_cancel: Option<Arc<AtomicBool>>,
    ) -> TaeResult<AutoMixPipelineOutcome> {
        self.prepare_for_outputs(ctx,on_state,external_cancel,&[], [&ctx.current.source, &ctx.next.source])
    }

    /// Analyze managed files while binding the plan to the original queue sources.
    pub fn prepare_with_analysis_sources(
        &self,
        ctx: &AutoMixPrepareContext,
        paths: &[String; 2],
        on_state: Option<AutoMixStateCallback>,
        external_cancel: Option<Arc<AtomicBool>>,
    ) -> TaeResult<AutoMixPipelineOutcome> {
        self.prepare_for_outputs(ctx, on_state, external_cancel, &[], [&paths[0], &paths[1]])
    }
    /// Select once on this leader; bind that exact native shared plan independently
    /// on every follower. No output submits until all current native tickets are ready.
    pub fn prepare_group(&self,ctx:&AutoMixPrepareContext,on_state:Option<AutoMixStateCallback>,external_cancel:Arc<AtomicBool>,followers:&[Engine])->TaeResult<AutoMixPipelineOutcome>{
        if followers.is_empty(){return Err(TaeError::InvalidArgument)}
        self.prepare_for_outputs(ctx,on_state,Some(external_cancel),followers, [&ctx.current.source, &ctx.next.source])
    }
    fn prepare_for_outputs(
        &self,
        ctx: &AutoMixPrepareContext,
        on_state: Option<AutoMixStateCallback>,
        external_cancel: Option<Arc<AtomicBool>>,
        followers: &[Engine],
        sources: [&String; 2],
    ) -> TaeResult<AutoMixPipelineOutcome> {
        if ctx.mode == AutoMixMode::Off {
            return Err(TaeError::InvalidArgument);
        }

        // Fence stale preparations before beginning a new run.
        self.cancel_active();
        let revision = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        let cancel_flag = external_cancel.unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
        let cancel_token = Arc::new(AutoMixCancel::new(0)?);
        *self.active_job.lock() = Some(ActiveJobState {
            revision,
            cancel_flag: Arc::clone(&cancel_flag),
            cancel_token: Arc::clone(&cancel_token),
        });

        let notify_state = |phase: &str, reason: &str| {
            if let Some(cb) = &on_state {
                cb(phase, reason);
            }
        };

        notify_state("preparing", "");

        let mut attempt = 0u32;
        let mut diagnostics = Vec::new();
        let result = loop {
            match self.run_once(
                ctx,
                revision,
                &cancel_flag,
                &cancel_token,
                attempt,
                &mut diagnostics,
                on_state.as_ref(),
                followers,
                sources,
            ) {
                Ok(outcome) => break Ok(outcome),
                Err((stage, err)) => {                    for f in followers{let _=f.cancel_native_automix();}



                    if self.is_stale(revision, &cancel_flag, &cancel_token) {
                        break Err(TaeError::Cancelled);
                    }
                    eprintln!("AutoMix preparation failed at {stage} (attempt {attempt}): {err}");
                    let reason = normalize_reason_token(&err, stage);
                    if attempt >= 2 || !TRANSIENT_REASONS.contains(&reason.as_str()) {
                        notify_state("degraded", &reason);
                        let _ = self.engine.cancel_native_automix();
                        break Err(TaeError::EngineOperation(reason));
                    }
                    if let Err(deadline_err) = self.check_time_available(ctx, None) {
                        let why = normalize_reason_token(&deadline_err, stage);
                        notify_state("degraded", &why);
                        let _ = self.engine.cancel_native_automix();
                        break Err(TaeError::EngineOperation(why));
                    }
                    diagnostics.push(AutoMixDiagnosticEntry {
                        stage: stage.into(),
                        outcome: "retry".into(),
                        reason: reason.clone(),
                        elapsed_ms: 0,
                        attempt,
                    });
                    notify_state("preparing", "retrying");
                    let _ = self.engine.cancel_native_automix();
                    let backoff_ms = if attempt == 0 { 250 } else { 1000 };
                    attempt += 1;
                    let sleep_until = Instant::now() + Duration::from_millis(backoff_ms);
                    while Instant::now() < sleep_until {
                        if self.is_stale(revision, &cancel_flag, &cancel_token) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    if self.is_stale(revision, &cancel_flag, &cancel_token) {
                        break Err(TaeError::Cancelled);
                    }
                }
            }
        };

        let mut active = self.active_job.lock();
        if active.as_ref().is_some_and(|j| j.revision == revision) {
            *active = None;
        }
        if let Ok(ref ok) = result {
            self.submitted_plan_id.store(ok.plan_id, Ordering::Release);
            notify_state("ready", "");
        }
        result
    }

    fn is_stale(
        &self,
        revision: u64,
        cancel_flag: &AtomicBool,
        cancel_token: &AutoMixCancel,
    ) -> bool {
        self.revision.load(Ordering::Acquire) != revision
            || cancel_flag.load(Ordering::Acquire)
            || cancel_token.is_cancelled()
    }

    fn check_current(
        &self,
        revision: u64,
        cancel_flag: &AtomicBool,
        cancel_token: &AutoMixCancel,
    ) -> TaeResult<()> {
        if self.is_stale(revision, cancel_flag, cancel_token) {
            return Err(TaeError::Cancelled);
        }
        Ok(())
    }

    fn live_position(&self, ctx: &AutoMixPrepareContext) -> f64 {
        if let Ok(live) = self.engine.playback_info()
            && live.source == ctx.current.source
        {
            return live.position;
        }
        ctx.playback.position
    }

    fn check_time_available(
        &self,
        ctx: &AutoMixPrepareContext,
        selection_start: Option<f64>,
    ) -> TaeResult<()> {
        let duration = if ctx.playback.duration > 0.0 {
            ctx.playback.duration
        } else {
            ctx.current.duration_seconds.unwrap_or(0.0)
        };
        let tail_margin = if ctx.mode == AutoMixMode::AiDJ {
            8.0
        } else {
            4.0
        };
        let limit = selection_start.unwrap_or(duration - tail_margin);
        let pos = self.live_position(ctx);
        if !limit.is_finite() || pos >= limit - AUTOMIX_COMMIT_MARGIN_SECONDS {
            return Err(TaeError::EngineOperation(
                "preparation_missed_boundary".into(),
            ));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn run_once(
        &self,
        ctx: &AutoMixPrepareContext,
        revision: u64,
        cancel_flag: &Arc<AtomicBool>,
        cancel_token: &Arc<AutoMixCancel>,
        attempt: u32,
        diagnostics: &mut Vec<AutoMixDiagnosticEntry>,
        on_state: Option<&AutoMixStateCallback>,
        followers:&[Engine],
        sources: [&String; 2],
    ) -> Result<AutoMixPipelineOutcome, (&'static str, TaeError)> {
        self.check_current(revision, cancel_flag, cancel_token)
            .map_err(|e| ("source", e))?;
        self.check_time_available(ctx, None)
            .map_err(|e| ("source", e))?;
        if ctx.playback.is_dsd
            || (ctx.playback.playback_rate > 0.0
                && (ctx.playback.playback_rate - 1.0).abs() > 1e-6)
        {
            return Err((
                "source",
                TaeError::EngineOperation("manual_transport_or_dsd".into()),
            ));
        }

        let current_dur = if ctx.playback.duration > 0.0 {
            ctx.playback.duration
        } else {
            ctx.current.duration_seconds.unwrap_or(0.0)
        };
        let next_dur = ctx.next.duration_seconds.unwrap_or(0.0);
        let cur_range = track_range_seconds(&ctx.current, current_dur).map_err(|e| ("source", e))?;
        let nxt_range = track_range_seconds(&ctx.next, next_dur).map_err(|e| ("source", e))?;
        let ranges = [cur_range, nxt_range];

        // Stage 1: Source identification
        let src_start = Instant::now();
        let mut identities = Vec::with_capacity(2);
        let mut hashes = Vec::with_capacity(2);
        for src in sources {
            self.check_current(revision, cancel_flag, cancel_token)
                .map_err(|e| ("source", e))?;
            if !ctx.allow_source_uris && is_non_file_uri(src) {
                return Err((
                    "source",
                    TaeError::EngineOperation("actual_online_source_identity_unavailable".into()),
                ));
            }
            let id = self
                .engine
                .identify_automix_source(src, Some(cancel_token))
                .map_err(|e| ("source", e))?;
            let hash = if !id.source_identity.is_empty() {
                id.source_identity.clone()
            } else {
                id.track_key.clone()
            };
            hashes.push(hash);
            identities.push(id);
        }
        diagnostics.push(AutoMixDiagnosticEntry {
            stage: "source".into(),
            outcome: "ok".into(),
            reason: String::new(),
            elapsed_ms: src_start.elapsed().as_millis() as u64,
            attempt,
        });

        let current_identity = identities.remove(0);
        let next_identity = identities.remove(0);
        let params_sha = default_parameters_sha256();

        // Stage 2: 30s Boundary Window Analysis + Persistent Window Cache
        let analysis_start = Instant::now();
        let starts = [
            auto_mix_boundary_starts(ranges[0].1 - ranges[0].0, ctx.mode, 0),
            auto_mix_boundary_starts(ranges[1].1 - ranges[1].0, ctx.mode, 1),
        ];
        let mut memory_windows: HashMap<String, AutoMixFeatures> = HashMap::new();
        let mut deck_windows: [Vec<AutoMixFeatures>; 2] = [Vec::new(), Vec::new()];

        // Analyze primary boundary window for deck 0 then deck 1 first.
        for deck in 0..2 {
            let feat = self
                .analyze_window(
                    sources[deck],
                    &hashes[deck],
                    ranges[deck],
                    &params_sha,
                    starts[deck][0],
                    AnalysisPriority::BoundaryTransition,
                    revision,
                    cancel_flag,
                    cancel_token,
                    &mut memory_windows,
                    diagnostics,
                    attempt,
                )
                .map_err(|e| ("analysis", e))?;
            self.check_time_available(ctx, None)
                .map_err(|e| ("analysis", e))?;
            deck_windows[deck].push(feat);
        }
        // Then extended DJ windows.
        for deck in 0..2 {
            for &start in starts[deck].iter().skip(1) {
                let feat = self
                    .analyze_window(
                        sources[deck],
                        &hashes[deck],
                        ranges[deck],
                        &params_sha,
                        start,
                        AnalysisPriority::BoundaryTransition,
                        revision,
                        cancel_flag,
                        cancel_token,
                        &mut memory_windows,
                        diagnostics,
                        attempt,
                    )
                    .map_err(|e| ("analysis", e))?;
                self.check_time_available(ctx, None)
                    .map_err(|e| ("analysis", e))?;
                deck_windows[deck].push(feat);
            }
        }
        diagnostics.push(AutoMixDiagnosticEntry {
            stage: "analysis".into(),
            outcome: "ok".into(),
            reason: String::new(),
            elapsed_ms: analysis_start.elapsed().as_millis() as u64,
            attempt,
        });

        let current_features = deck_windows[0][0].clone();
        let next_features = deck_windows[1][0].clone();

        // Stage 3: Native Selection (`TAE_SelectAutoMix` with `twilight-rules-5`)
        let sel_start = Instant::now();
        let mut material_dir_guard: Option<MaterialDirGuard> = None;
        let stems_available = ctx.allow_stem_enhancement
            && self
                .stem_service
                .as_ref()
                .is_some_and(|s| s.is_enabled_and_ready());
        let material_dir = if stems_available {
            self.stem_service
                .as_ref()
                .and_then(|s| s.create_material_dir().ok())
                .map(|dir| {
                    let path_str = dir.to_string_lossy().into_owned();
                    material_dir_guard = Some(MaterialDirGuard {
                        service: Arc::clone(self.stem_service.as_ref().unwrap()),
                        dir,
                    });
                    path_str
                })
        } else {
            None
        };

        let mut request_map = serde_json::Map::new();
        request_map.insert(
            "ruleVersion".into(),
            Value::String(TWILIGHT_AUTOMIX_RULE_VERSION.into()),
        );
        request_map.insert("currentSource".into(), Value::String(ctx.current.source.clone()));
        request_map.insert("nextSource".into(), Value::String(ctx.next.source.clone()));
        request_map.insert(
            "currentSourceStartSeconds".into(),
            json!(ranges[0].0),
        );
        request_map.insert("currentSourceEndSeconds".into(), json!(ranges[0].1));
        request_map.insert("nextSourceStartSeconds".into(), json!(ranges[1].0));
        request_map.insert("nextSourceEndSeconds".into(), json!(ranges[1].1));
        request_map.insert(
            "currentFeatures".into(),
            serde_json::to_value(&current_features).map_err(|e| ("selection", e.into()))?,
        );
        request_map.insert(
            "nextFeatures".into(),
            serde_json::to_value(&next_features).map_err(|e| ("selection", e.into()))?,
        );
        request_map.insert(
            "currentWindows".into(),
            serde_json::to_value(&deck_windows[0]).map_err(|e| ("selection", e.into()))?,
        );
        request_map.insert(
            "nextWindows".into(),
            serde_json::to_value(&deck_windows[1]).map_err(|e| ("selection", e.into()))?,
        );
        let min_lead = AUTOMIX_COMMIT_MARGIN_SECONDS + AUTOMIX_SELECTION_LEAD_SECONDS;
        request_map.insert(
            "minimumCurrentStartSeconds".into(),
            json!(self.live_position(ctx) + min_lead),
        );
        if let Some(ref mat_dir) = material_dir {
            request_map.insert("materialDirectory".into(), Value::String(mat_dir.clone()));
        }

        if !followers.is_empty(){
            let mut minimum = self.live_position(ctx) + min_lead;
            for e in std::iter::once(&self.engine).chain(followers){
                let status=e.dsp_graph_status().map_err(|e|("selection",e))?;
                if matches!(status.apply_state.as_deref(),Some("failed"|"pending"))||matches!(status.compile_state.as_str(),"failed"|"compiling")||status.total_latency_frames>0 && status.latency_sample_rate==0{return Err(("selection",TaeError::EngineOperation("dsp_not_applied".into())))}
                let p=e.playback_info().map_err(|e|("selection",e))?;
                minimum=minimum.max(p.position+min_lead+status.total_latency_frames as f64/f64::from(status.latency_sample_rate.max(1)));
            }
            request_map.insert("minimumCurrentStartSeconds".into(),json!(minimum));
        }
        let mut select_req = Value::Object(request_map.clone());
        let mut selection = self
            .engine
            .select_automix(&select_req)
            .map_err(|e| ("selection", e))?;
        if !selection.ok && selection.reason.starts_with("material_export_") && material_dir.is_some()
        {
            material_dir_guard.take();
            request_map.remove("materialDirectory");
            select_req = Value::Object(request_map.clone());
            selection = self
                .engine
                .select_automix(&select_req)
                .map_err(|e| ("selection", e))?;
        }
        let _ = &select_req;
        if selection.stem_directory.is_none() {
            material_dir_guard.take();
        }
        if !selection.ok {
            let why = if selection.reason.is_empty() {
                "no_safe_boundary_candidate".to_string()
            } else {
                selection.reason.clone()
            };
            return Err(("selection", TaeError::EngineOperation(why)));
        }
        self.check_time_available(ctx, Some(selection.current_start_seconds))
            .map_err(|e| ("selection", e))?;
        diagnostics.push(AutoMixDiagnosticEntry {
            stage: "selection".into(),
            outcome: "ok".into(),
            reason: String::new(),
            elapsed_ms: sel_start.elapsed().as_millis() as u64,
            attempt,
        });

        let mut follower_selections=Vec::new();let mut follower_dirs=Vec::new();
        if !followers.is_empty(){
            let plan=selection.shared_plan.as_ref().ok_or_else(||("selection",TaeError::EngineOperation("shared_selection_required".into())))?;
            if plan["currentEntryId"].as_str()!=ctx.current.queue_entry_id.as_deref()||plan["nextEntryId"].as_str()!=ctx.next.queue_entry_id.as_deref(){return Err(("selection",TaeError::EngineOperation("shared_source_binding_mismatch".into())))}
            for f in followers{
                let mut r=request_map.clone();r.remove("materialDirectory");
                if selection.stem_directory.is_some()&&let Some(stems)=&self.stem_service&&let Ok(dir)=stems.create_material_dir(){r.insert("materialDirectory".into(),json!(dir.to_string_lossy()));follower_dirs.push(MaterialDirGuard{service:stems.clone(),dir});}
                r.insert("sharedPlan".into(),plan.clone());
                let bound:AutoMixSelection=serde_json::from_value(f.bind_bridge_automix_selection(&Value::Object(r)).map_err(|e|("selection",e))?).map_err(|e|("selection",e.into()))?;
                if !bound.ok||bound.selection_id==0{return Err(("selection",TaeError::EngineOperation(if bound.reason.is_empty(){"shared_plan_binding_failed".into()}else{bound.reason})))}
                follower_selections.push(bound);
            }
        }
        request_map.insert("selectionId".into(), json!(selection.selection_id));

        // Stage 4: Optional Demucs Stem Arrangement (fallback to basic AutoMix on any error)
        let mut stem_enhanced = false;
        if ctx.allow_stem_enhancement
            && selection.stem_directory.is_some()
            && !selection.inputs.is_empty()
            && selection.channels <= 2
            && let Some(stems) = &self.stem_service
        {
            let stem_start = Instant::now();
            match stems.prepare_stems(&selection, self.live_position(ctx), Some(cancel_flag)) {
                Ok(Some(materials_obj)) => {
                    if let Some(obj) = materials_obj.as_object() {
                        for (k, v) in obj {
                            request_map.insert(k.clone(), v.clone());
                        }
                    }
                    stem_enhanced = true;
                    diagnostics.push(AutoMixDiagnosticEntry {
                        stage: "stems".into(),
                        outcome: "ok".into(),
                        reason: String::new(),
                        elapsed_ms: stem_start.elapsed().as_millis() as u64,
                        attempt,
                    });
                }
                Ok(None) => {}
                Err(err) => {
                    if self.is_stale(revision, cancel_flag, cancel_token) {
                        return Err(("stems", TaeError::Cancelled));
                    }
                    let why = normalize_reason_token(&err, "stems");
                    diagnostics.push(AutoMixDiagnosticEntry {
                        stage: "stems".into(),
                        outcome: "fallback".into(),
                        reason: why,
                        elapsed_ms: stem_start.elapsed().as_millis() as u64,
                        attempt,
                    });
                }
            }
        }

        // Stage 5 & 6: `TAE_PrepareAutoMix` + poll `playback_info` for `auto_mix_state == "ready"`
        let prep_start = Instant::now();
        self.check_time_available(ctx, Some(selection.current_start_seconds))
            .map_err(|e| ("prepare", e))?;
        let mut follower_materials = Vec::new();
        if stem_enhanced && let Some(stems) = &self.stem_service {
            let stem_start = Instant::now();
            for (f, s) in followers.iter().zip(&follower_selections) {
                if self.is_stale(revision, cancel_flag, cancel_token) {
                    return Err(("stems", TaeError::Cancelled));
                }
                let live = f.playback_info().map_err(|e| ("stems", e))?;
                match stems.prepare_stems(s, live.position, Some(cancel_flag)) {
                    Ok(Some(material)) => follower_materials.push(material),
                    Ok(None) => {
                        stem_enhanced = false;
                        break;
                    }
                    Err(err) => {
                        if self.is_stale(revision, cancel_flag, cancel_token) {
                            return Err(("stems", TaeError::Cancelled));
                        }
                        let why = normalize_reason_token(&err, "stems");
                        diagnostics.push(AutoMixDiagnosticEntry {
                            stage: "stems".into(),
                            outcome: "fallback".into(),
                            reason: why,
                            elapsed_ms: stem_start.elapsed().as_millis() as u64,
                            attempt,
                        });
                        stem_enhanced = false;
                        break;
                    }
                }
            }
        }
        if !stem_enhanced {
            strip_stem_material_fields(&mut request_map);
        }
        for (ix, (f, s)) in followers.iter().zip(&follower_selections).enumerate() {
            let mat = stem_enhanced.then(|| &follower_materials[ix]);
            let r = build_follower_prepare_request(&request_map, s.selection_id, mat);
            if let Err(err) = f.prepare_automix(&Value::Object(r)) {
                if let Ok(status) = f.playback_info()
                    && !status.auto_mix_reason.is_empty()
                {
                    return Err(("prepare", TaeError::EngineOperation(status.auto_mix_reason)));
                }
                return Err(("prepare", err));
            }
        }
        let prep_req = Value::Object(request_map);
        if let Err(err) = self.engine.prepare_automix(&prep_req) {
            if let Some(cb) = on_state {
                cb("preparing", "");
            }
            self.check_current(revision, cancel_flag, cancel_token)
                .map_err(|e| ("prepare", e))?;
            if let Ok(status) = self.engine.playback_info()
                && !status.auto_mix_reason.is_empty()
            {
                return Err(("prepare", TaeError::EngineOperation(status.auto_mix_reason)));
            }
            return Err(("prepare", err));
        }
        if let Some(cb) = on_state {
            cb("preparing", "");
        }
        self.check_current(revision, cancel_flag, cancel_token)
            .map_err(|e| ("prepare", e))?;

        let mut follower_ids=Vec::new();
        let mut plan_id = 0u64;
        for _ in 0..220 {
            self.check_current(revision, cancel_flag, cancel_token)
                .map_err(|e| ("prepare", e))?;
            self.check_time_available(ctx, Some(selection.current_start_seconds))
                .map_err(|e| ("prepare", e))?;
            let status = self
                .engine
                .playback_info()
                .map_err(|e| ("prepare", e))?;
            self.check_current(revision, cancel_flag, cancel_token)
                .map_err(|e| ("prepare", e))?;
            if status.auto_mix_state == "ready" {
                follower_ids.clear();let mut waiting=false;
                for f in followers{
                    let st=f.playback_info().map_err(|e|("prepare",e))?;
                    match st.auto_mix_state.as_str(){"ready"=>{let id=st.auto_mix_plan_id.parse::<u64>().unwrap_or(0);if id==0{return Err(("prepare",TaeError::EngineOperation("stale_native_preparation".into())))}follower_ids.push(id);},"preparing"=>waiting=true,_=>return Err(("prepare",TaeError::EngineOperation(if st.auto_mix_reason.is_empty(){"group_native_preparation_failed".into()}else{st.auto_mix_reason})))}
                }
                if waiting{std::thread::sleep(Duration::from_millis(40));continue;}
                plan_id = status.auto_mix_plan_id.parse::<u64>().unwrap_or(0);
                if status.auto_mix_decode_ms > 0.0 {
                    diagnostics.push(AutoMixDiagnosticEntry {
                        stage: "decode".into(),
                        outcome: "ok".into(),
                        reason: String::new(),
                        elapsed_ms: status.auto_mix_decode_ms.round() as u64,
                        attempt,
                    });
                }
                break;
            }
            if status.auto_mix_state != "preparing" {
                let why = if status.auto_mix_reason.is_empty() {
                    "native_preparation_failed".to_string()
                } else {
                    status.auto_mix_reason
                };
                return Err(("prepare", TaeError::EngineOperation(why)));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if plan_id == 0 {
            return Err((
                "prepare",
                TaeError::EngineOperation("native_preparation_timeout".into()),
            ));
        }
        diagnostics.push(AutoMixDiagnosticEntry {
            stage: "prepare".into(),
            outcome: "ok".into(),
            reason: String::new(),
            elapsed_ms: prep_start.elapsed().as_millis() as u64,
            attempt,
        });

        // Stage 7: `TAE_SubmitAutoMix(plan_id)`
        let sub_start = Instant::now();
        self.check_time_available(ctx, Some(selection.current_start_seconds))
            .map_err(|e| ("submit", e))?;
        for (e,id) in std::iter::once((&self.engine,plan_id)).chain(followers.iter().zip(follower_ids.iter().copied())){
            let s=e.playback_info().map_err(|e|("submit",e))?;
            if s.auto_mix_state!="ready"||s.auto_mix_plan_id.parse::<u64>()!=Ok(id){return Err(("submit",TaeError::EngineOperation("stale_native_preparation".into())))}
        }
        self.engine
            .submit_automix(plan_id)
            .map_err(|e| ("submit", e))?;
        for (e,id) in followers.iter().zip(follower_ids.iter().copied()){
            if let Err(failure)=e.submit_automix(id){for m in std::iter::once(&self.engine).chain(followers){let _=m.cancel_native_automix();}return Err(("partial_commit",TaeError::EngineOperation(format!("group_partial_commit: {failure}"))));}
        }
        self.check_current(revision, cancel_flag, cancel_token)
            .map_err(|e| ("submit", e))?;
        diagnostics.push(AutoMixDiagnosticEntry {
            stage: "submit".into(),
            outcome: "ok".into(),
            reason: String::new(),
            elapsed_ms: sub_start.elapsed().as_millis() as u64,
            attempt,
        });

        // Explicitly release material dir after prepare+submit completes.
        drop(material_dir_guard);

        // Stage 8: Non-blocking background full-track window cache warming
        if ctx.background_analysis {
            self.spawn_background_warming(
                [sources[0].clone(), sources[1].clone()],
                [hashes[0].clone(), hashes[1].clone()],
                ranges,
                params_sha,
            );
        }

        Ok(AutoMixPipelineOutcome {
            current_identity,
            next_identity,
            current_features,
            next_features,
            selection,
            bridge_bound: !followers.is_empty(),
            bridge_response: json!({ "ok": true, "planId": plan_id,"followerPlanIds":follower_ids }),
            plan_id,
            stem_enhanced,
            diagnostics: diagnostics.clone(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn analyze_window(
        &self,
        source: &str,
        source_identity: &str,
        range: (f64, f64),
        params_sha: &str,
        start: f64,
        priority: AnalysisPriority,
        revision: u64,
        cancel_flag: &AtomicBool,
        cancel_token: &Arc<AutoMixCancel>,
        memory_windows: &mut HashMap<String, AutoMixFeatures>,
        diagnostics: &mut Vec<AutoMixDiagnosticEntry>,
        attempt: u32,
    ) -> TaeResult<AutoMixFeatures> {
        self.check_current(revision, cancel_flag, cancel_token)?;
        let duration = range.1 - range.0;
        let identity = TwilightAutoMixWindowIdentity {
            source_identity: source_identity.to_string(),
            source_start_seconds: range.0,
            source_end_seconds: range.1,
            model_version: TWILIGHT_AUTOMIX_MODEL_VERSION.to_string(),
            parameters_sha256: params_sha.to_string(),
            window_start_seconds: start,
            window_end_seconds: (start + 30.0).min(duration),
        };
        let mem_key = twilight_automix_window_key(&identity)?;
        if let Some(hit) = memory_windows.get(&mem_key) {
            return Ok(hit.clone());
        }
        match self.window_cache.lock().get(&identity) {
            Ok(Some(hit)) => {
                memory_windows.insert(mem_key, hit.clone());
                return Ok(hit);
            }
            Ok(None) => {}
            Err(_) => {
                diagnostics.push(AutoMixDiagnosticEntry {
                    stage: "cache".into(),
                    outcome: "fallback".into(),
                    reason: "cache_read_failed".into(),
                    elapsed_ms: 0,
                    attempt,
                });
            }
        }
        let opts = json!({
            "sourceIdentity": source_identity,
            "sourceStartSeconds": range.0,
            "sourceEndSeconds": range.1,
            "rangeStartSeconds": start,
        })
        .to_string();
        let output = self.pool.run_blocking(
            priority,
            AnalysisTask::AutoMix {
                source: source.to_string(),
                options_json: Some(opts),
            },
            Some(Arc::clone(cancel_token)),
        )?;
        self.check_current(revision, cancel_flag, cancel_token)?;
        let features = match output {
            AnalysisOutput::AutoMix(res) => res.features,
            _ => return Err(TaeError::InternalError),
        };
        if !is_twilight_automix_window_result(&identity, &features) {
            return Err(TaeError::EngineOperation(
                "analysis_coverage_mismatch".into(),
            ));
        }
        memory_windows.insert(mem_key.clone(), features.clone());
        self.legacy_cache
            .lock()
            .put(mem_key, features.clone());
        if self.window_cache.lock().set(&identity, &features).is_err() {
            diagnostics.push(AutoMixDiagnosticEntry {
                stage: "cache".into(),
                outcome: "fallback".into(),
                reason: "cache_write_failed".into(),
                elapsed_ms: 0,
                attempt,
            });
        }
        Ok(features)
    }

    fn spawn_background_warming(
        &self,
        sources: [String; 2],
        hashes: [String; 2],
        ranges: [(f64, f64); 2],
        params_sha: String,
    ) {
        let cancel_bg = Arc::new(AtomicBool::new(false));
        if let Some(prev) = self.background_cancel.lock().replace(Arc::clone(&cancel_bg)) {
            prev.store(true, Ordering::Release);
        }
        let pool = Arc::clone(&self.pool);
        let cache = Arc::clone(&self.window_cache);
        let _ = std::thread::Builder::new()
            .name("twilight-automix-bg-warm".into())
            .spawn(move || {
                for deck in 0..2 {
                    let duration = ranges[deck].1 - ranges[deck].0;
                    let mut start = 0.0;
                    while start < duration {
                        if cancel_bg.load(Ordering::Acquire) {
                            return;
                        }
                        let identity = TwilightAutoMixWindowIdentity {
                            source_identity: hashes[deck].clone(),
                            source_start_seconds: ranges[deck].0,
                            source_end_seconds: ranges[deck].1,
                            model_version: TWILIGHT_AUTOMIX_MODEL_VERSION.to_string(),
                            parameters_sha256: params_sha.clone(),
                            window_start_seconds: start,
                            window_end_seconds: (start + 30.0).min(duration),
                        };
                        let already_cached = cache
                            .lock()
                            .get(&identity)
                            .ok()
                            .flatten()
                            .is_some();
                        if !already_cached {
                            let opts = json!({
                                "sourceIdentity": hashes[deck],
                                "sourceStartSeconds": ranges[deck].0,
                                "sourceEndSeconds": ranges[deck].1,
                                "rangeStartSeconds": start,
                            })
                            .to_string();
                            if let Ok(AnalysisOutput::AutoMix(res)) = pool.run_blocking(
                                AnalysisPriority::Background,
                                AnalysisTask::AutoMix {
                                    source: sources[deck].clone(),
                                    options_json: Some(opts),
                                },
                                None,
                            ) && is_twilight_automix_window_result(&identity, &res.features)
                            {
                                let _ = cache.lock().set(&identity, &res.features);
                            }
                        }
                        start += 30.0;
                    }
                }
            });
    }
}

struct MaterialDirGuard {
    service: Arc<AutoMixStemService>,
    dir: PathBuf,
}

impl Drop for MaterialDirGuard {
    fn drop(&mut self) {
        self.service.release_material_dir(&self.dir);
    }
}

// =========================================================================
// Runtime Path & Stem Pack Discovery / Probe (`AutoMixStemDetector`)
// =========================================================================

/// Validates that a stem runtime / Python executable path stays free of Windows UNC & traversal hazards.
pub fn validate_safe_runtime_path(path: &Path) -> TaeResult<()> {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() || raw.contains('\0') {
        return Err(TaeError::InvalidArgument);
    }
    if raw.starts_with(r"\\") || raw.starts_with("//") {
        return Err(TaeError::EngineOperation(format!(
            "UNC/network runtime path rejected: {raw}"
        )));
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(TaeError::EngineOperation(format!(
                "path traversal component rejected: {raw}"
            )));
        }
    }
    Ok(())
}

/// Entry inside `model.lock.json` specifying expected file relative path and SHA-256 checksum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelLockArtifact {
    pub path: String,
    pub sha256: String,
    #[serde(default)]
    pub size: Option<u64>,
}

/// Parsed `model.lock.json` schema for AutoMix stem model verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ModelLockManifest {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub model_name: String,
    #[serde(default)]
    pub model_version: String,
    #[serde(default)]
    pub checkpoint_sha256: String,
    #[serde(default)]
    pub artifacts: Vec<ModelLockArtifact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct StemPackManifest {
    #[serde(default)]
    pub model_version: String,
    #[serde(default)]
    pub checkpoint_sha256: String,
    #[serde(default)]
    pub python: Option<String>,
    #[serde(default)]
    pub checkpoint: Option<String>,
}

/// Computes lowercase hex SHA-256 using 256 KiB streaming reads (`STEM_HASH_BUFFER_BYTES`).
pub fn stream_sha256_256kib(path: &Path) -> TaeResult<String> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STEM_HASH_BUFFER_BYTES];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

/// Verifies `model.lock.json` integrity against `models_dir`.
pub fn verify_model_lock_manifest(
    manifest: &ModelLockManifest,
    models_dir: &Path,
) -> TaeResult<()> {
    validate_safe_runtime_path(models_dir)?;
    for art in &manifest.artifacts {
        let rel = Path::new(&art.path);
        validate_safe_runtime_path(rel)?;
        let full = models_dir.join(rel);
        if !full.is_file() {
            return Err(TaeError::EngineOperation(format!(
                "missing stem model artifact: {}",
                full.display()
            )));
        }
        if let Some(expected_len) = art.size {
            let meta = fs::metadata(&full)?;
            if meta.len() != expected_len {
                return Err(TaeError::EngineOperation(format!(
                    "stem artifact size mismatch for `{}`: expected {}, got {}",
                    art.path,
                    expected_len,
                    meta.len()
                )));
            }
        }
        let actual_sha = stream_sha256_256kib(&full)?;
        if !actual_sha.eq_ignore_ascii_case(&art.sha256) {
            return Err(TaeError::EngineOperation(format!(
                "stem artifact SHA-256 mismatch for `{}`",
                art.path
            )));
        }
    }
    Ok(())
}

/// Resolves `resources/automix-stems` directory containing `probe.py` and `worker.py`.
#[must_use]
pub fn resolve_automix_stems_resource_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(env_dir) = std::env::var("TWILIGHT_AUTOMIX_STEM_WORKER_DIR")
        && !env_dir.trim().is_empty()
    {
        candidates.push(PathBuf::from(env_dir));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("automix-stems"));
        candidates.push(dir.join("resources").join("automix-stems"));
        if let Some(p1) = dir.parent() {
            candidates.push(p1.join("automix-stems"));
            candidates.push(p1.join("resources").join("automix-stems"));
            if let Some(p2) = p1.parent() {
                candidates.push(p2.join("resources").join("automix-stems"));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("resources").join("automix-stems"));
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../resources/automix-stems"),
    );
    candidates
        .into_iter()
        .find(|d| d.join("worker.py").is_file() && d.join("probe.py").is_file())
}

#[cfg(unix)]
fn unix_decoder(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(unix)]
fn decoder_in(dir: &Path) -> Option<PathBuf> {
    ["7zz", "7z", "7za"].into_iter().map(|name| dir.join(name)).find(|path| unix_decoder(path))
}

/// Prefer the packaged decoder over a system install. Never search the working directory.
#[cfg(unix)]
#[must_use]
pub fn resolve_7za_exe() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TWILIGHT_7ZA_EXE").map(PathBuf::from).filter(|p| unix_decoder(p)) {
        return Some(path);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && let Some(decoder) = decoder_in(&dir.join("resources/automix-stems"))
    {
        return Some(decoder);
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| decoder_in(&dir))
}

/// Resolves `7za.exe` dynamically without storing `.exe` binaries inside the repo.
#[cfg(windows)]
#[must_use]
pub fn resolve_7za_exe() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("TWILIGHT_7ZA_EXE") {
        let path = PathBuf::from(p.trim());
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(dir) = resolve_automix_stems_resource_dir() {
        let p = dir.join("7za.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for base in [Some(dir), dir.parent(), dir.parent().and_then(Path::parent)]
            .into_iter()
            .flatten()
        {
            for sub in ["7za.exe", "automix-stems/7za.exe", "resources/automix-stems/7za.exe"] {
                let p = base.join(sub);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for entry in std::env::split_paths(&path_var) {
            let p = entry.join("7za.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn read_managed_pack_ids(root: &Path) -> Vec<String> {
    let active_path = root.join("active.json");
    let Ok(raw) = fs::read_to_string(&active_path) else {
        return Vec::new();
    };
    let Ok(arr) = serde_json::from_str::<Vec<Value>>(&raw) else {
        return Vec::new();
    };
    arr.into_iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .filter(|id| is_24_or_64_lower_hex(id))
        .take(16)
        .collect()
}

/// Returns ordered managed stem pack directories from `<userData>/automix-stem-packs/active.json`.
#[must_use]
pub fn managed_stem_pack_directories(user_data_root: &Path) -> Vec<PathBuf> {
    let packs_root = user_data_root.join("automix-stem-packs");
    read_managed_pack_ids(&packs_root)
        .into_iter()
        .map(|id| packs_root.join(id))
        .collect()
}

/// Lists all candidate stem pack directories matching Electron `engineIpc.ts` / `autoMixCorePlatform.ts`.
#[must_use]
pub fn candidate_stem_pack_directories(user_data_root: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(root) = user_data_root {
        out.extend(managed_stem_pack_directories(root));
    }
    if let Ok(env_pack) = std::env::var("TWILIGHT_AUTOMIX_STEM_PACK")
        && !env_pack.trim().is_empty()
    {
        out.push(PathBuf::from(env_pack.trim()));
    }
    let mut bases = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        bases.push(dir.to_path_buf());
        if let Some(p1) = dir.parent() {
            bases.push(p1.to_path_buf());
            if let Some(p2) = p1.parent() {
                bases.push(p2.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        bases.push(cwd);
    }
    for base in bases {
        for name in [
            "automix-enhancement",
            "automix-enhancement-gpu",
            "automix-enhancement-cpu",
        ] {
            out.push(base.join(name));
        }
    }
    out
}

/// Probes whether the local AutoMix Python/Demucs stem runtime is safely installed (legacy status struct).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixStemRuntimeStatus {
    pub ready: bool,
    pub python_path: Option<PathBuf>,
    pub worker_script: Option<PathBuf>,
    pub models_dir: Option<PathBuf>,
    pub reason: String,
}

/// Individual stem pack probe result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixStemPackCapability {
    pub directory: PathBuf,
    pub cpu: bool,
    pub gpu: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_name: Option<String>,
}

/// Aggregated AutoMix stem capabilities matching Electron `AutoMixStemCapabilities`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixStemCapabilities {
    pub status: String, // "missing" | "ready" | "unavailable"
    pub cpu: bool,
    pub gpu: bool,
    pub packs: Vec<AutoMixStemPackCapability>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>, // "pack_invalid" | "runtime_unavailable" | "probe_timeout"
}

impl Default for AutoMixStemCapabilities {
    fn default() -> Self {
        Self {
            status: "missing".into(),
            cpu: false,
            gpu: false,
            packs: Vec::new(),
            reason: None,
        }
    }
}

impl AutoMixStemCapabilities {
    /// Selects the highest-priority pack matching `device` (`"auto" | "gpu" | "cpu"`).
    #[must_use]
    pub fn resolve_pack(&self, device: &str) -> Option<&Path> {
        match device {
            "gpu" => self
                .packs
                .iter()
                .find(|p| p.gpu)
                .map(|p| p.directory.as_path()),
            "cpu" => self
                .packs
                .iter()
                .find(|p| p.cpu)
                .map(|p| p.directory.as_path()),
            _ => self
                .packs
                .iter()
                .find(|p| p.gpu)
                .or_else(|| self.packs.iter().find(|p| p.cpu))
                .map(|p| p.directory.as_path()),
        }
    }

    #[must_use]
    pub fn device_available(&self, device: &str) -> bool {
        self.status == "ready"
            && match device {
                "gpu" => self.gpu,
                "cpu" => self.cpu,
                _ => self.cpu || self.gpu,
            }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProbeOutput {
    #[serde(default)]
    cpu: bool,
    #[serde(default)]
    gpu: bool,
    #[serde(default)]
    gpu_name: Option<String>,
}

fn validate_pack_layout(pack_dir: &Path) -> Result<(), &'static str> {
    validate_safe_runtime_path(pack_dir).map_err(|_| "pack_invalid")?;
    for rel in [
        "manifest.json",
        "model.lock.json",
        "runtime/python.exe",
        STEM_MODEL_REL_PATH,
    ] {
        if !pack_dir.join(rel).is_file() {
            return Err("pack_invalid");
        }
    }
    let manifest_raw = fs::read_to_string(pack_dir.join("manifest.json")).map_err(|_| "pack_invalid")?;
    let lock_raw = fs::read_to_string(pack_dir.join("model.lock.json")).map_err(|_| "pack_invalid")?;
    let manifest: StemPackManifest =
        serde_json::from_str(&manifest_raw).map_err(|_| "pack_invalid")?;
    let lock: ModelLockManifest =
        serde_json::from_str(&lock_raw).map_err(|_| "pack_invalid")?;
    if manifest.model_version != STEM_MODEL_VERSION
        || manifest.checkpoint_sha256 != lock.checkpoint_sha256
        || lock.checkpoint_sha256 != STEM_CHECKPOINT_SHA256
        || !is_64_lower_hex(&lock.checkpoint_sha256)
    {
        return Err("pack_invalid");
    }
    if lock.model_version != STEM_MODEL_VERSION {
        return Err("pack_invalid");
    }
    Ok(())
}

/// Runs `resources/automix-stems/probe.py <pack_dir>` with a 60s timeout and 64 KiB stdout cap.
pub fn run_stem_probe(
    pack_dir: &Path,
    worker_dir: Option<&Path>,
    cancel: Option<&AtomicBool>,
) -> Result<AutoMixStemPackCapability, &'static str> {
    validate_pack_layout(pack_dir)?;
    let w_dir = worker_dir
        .map(Path::to_path_buf)
        .or_else(resolve_automix_stems_resource_dir)
        .ok_or("runtime_unavailable")?;
    let probe_py = w_dir.join("probe.py");
    if !probe_py.is_file() {
        return Err("runtime_unavailable");
    }
    let python_exe = pack_dir.join("runtime").join("python.exe");
    let mut cmd = Command::new(&python_exe);
    cmd.arg(&probe_py)
        .arg(pack_dir)
        .current_dir(pack_dir)
        .env("PYTHONNOUSERSITE", "1")
        .env("PYTHONUTF8", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("OPENBLAS_NUM_THREADS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().map_err(|_| "runtime_unavailable")?;
    let deadline = Instant::now() + STEM_PROBE_TIMEOUT;
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("runtime_unavailable");
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = child.wait_with_output().map_err(|_| "runtime_unavailable")?;
                if !status.success() || out.stdout.len() > STEM_MAX_PROBE_STDOUT {
                    return Err("runtime_unavailable");
                }
                let stdout = String::from_utf8_lossy(&out.stdout);
                let json_str = stdout
                    .lines()
                    .find_map(|line| line.strip_prefix("TWILIGHT_STEM_CAPABILITIES="))
                    .ok_or("runtime_unavailable")?;
                let parsed: ProbeOutput =
                    serde_json::from_str(json_str).map_err(|_| "runtime_unavailable")?;
                if !parsed.cpu {
                    return Err("runtime_unavailable");
                }
                return Ok(AutoMixStemPackCapability {
                    directory: pack_dir.to_path_buf(),
                    cpu: parsed.cpu,
                    gpu: parsed.gpu,
                    gpu_name: parsed.gpu_name.filter(|s| !s.trim().is_empty()),
                });
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("probe_timeout");
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("runtime_unavailable");
            }
        }
    }
}

/// Inspects stem packs & runtime capabilities cleanly without loading separation weights.
pub struct AutoMixStemDetector {
    user_data_root: Option<PathBuf>,
    worker_dir: Option<PathBuf>,
    cached: Mutex<Option<AutoMixStemCapabilities>>,
}

impl Default for AutoMixStemDetector {
    fn default() -> Self {
        Self::new(None, None)
    }
}

impl AutoMixStemDetector {
    #[must_use]
    pub fn new(user_data_root: Option<PathBuf>, worker_dir: Option<PathBuf>) -> Self {
        Self {
            user_data_root,
            worker_dir,
            cached: Mutex::new(None),
        }
    }

    #[must_use]
    pub fn cached_capabilities(&self) -> AutoMixStemCapabilities {
        self.cached.lock().clone().unwrap_or_default()
    }

    /// Scans candidate directories and runs `probe.py`, caching results unless `refresh` is true.
    pub fn detect(&self, refresh: bool) -> AutoMixStemCapabilities {
        if !refresh && let Some(hit) = self.cached.lock().clone() {
            return hit;
        }
        let candidates = candidate_stem_pack_directories(self.user_data_root.as_deref());
        let mut saw_dir = false;
        let mut packs = Vec::new();
        let mut first_reason: Option<&'static str> = None;

        for dir in candidates {
            if !dir.is_dir() {
                continue;
            }
            saw_dir = true;
            match run_stem_probe(&dir, self.worker_dir.as_deref(), None) {
                Ok(cap) => packs.push(cap),
                Err(why) => {
                    first_reason.get_or_insert(why);
                }
            }
        }

        let caps = if !packs.is_empty() {
            let cpu = packs.iter().any(|p| p.cpu);
            let gpu = packs.iter().any(|p| p.gpu);
            AutoMixStemCapabilities {
                status: "ready".into(),
                cpu,
                gpu,
                packs,
                reason: None,
            }
        } else if !saw_dir {
            AutoMixStemCapabilities {
                status: "missing".into(),
                cpu: false,
                gpu: false,
                packs: Vec::new(),
                reason: None,
            }
        } else {
            AutoMixStemCapabilities {
                status: "unavailable".into(),
                cpu: false,
                gpu: false,
                packs: Vec::new(),
                reason: Some(first_reason.unwrap_or("runtime_unavailable").into()),
            }
        };
        *self.cached.lock() = Some(caps.clone());
        caps
    }

    /// Updates cached capabilities directly (e.g. immediately after a verified installation).
    pub fn set_cached_capabilities(&self, caps: AutoMixStemCapabilities) {
        *self.cached.lock() = Some(caps);
    }

    /// Static prerequisite check preserved for existing callers & unit tests.
    #[must_use]
    pub fn inspect(
        python_path: Option<&Path>,
        worker_script: Option<&Path>,
        models_dir: Option<&Path>,
        lock_file: Option<&Path>,
    ) -> AutoMixStemRuntimeStatus {
        let Some(py) = python_path else {
            return AutoMixStemRuntimeStatus {
                ready: false,
                python_path: None,
                worker_script: worker_script.map(Path::to_path_buf),
                models_dir: models_dir.map(Path::to_path_buf),
                reason: "python runtime not configured".into(),
            };
        };
        if let Err(err) = validate_safe_runtime_path(py) {
            return AutoMixStemRuntimeStatus {
                ready: false,
                python_path: Some(py.to_path_buf()),
                worker_script: worker_script.map(Path::to_path_buf),
                models_dir: models_dir.map(Path::to_path_buf),
                reason: err.to_string(),
            };
        }
        if !py.is_file() {
            return AutoMixStemRuntimeStatus {
                ready: false,
                python_path: Some(py.to_path_buf()),
                worker_script: worker_script.map(Path::to_path_buf),
                models_dir: models_dir.map(Path::to_path_buf),
                reason: "python executable missing".into(),
            };
        }
        let Some(worker) = worker_script.filter(|p| p.is_file()) else {
            return AutoMixStemRuntimeStatus {
                ready: false,
                python_path: Some(py.to_path_buf()),
                worker_script: worker_script.map(Path::to_path_buf),
                models_dir: models_dir.map(Path::to_path_buf),
                reason: "stem worker.py script missing".into(),
            };
        };
        if let (Some(lock_path), Some(m_dir)) = (lock_file, models_dir) {
            let Ok(raw) = fs::read_to_string(lock_path) else {
                return AutoMixStemRuntimeStatus {
                    ready: false,
                    python_path: Some(py.to_path_buf()),
                    worker_script: Some(worker.to_path_buf()),
                    models_dir: Some(m_dir.to_path_buf()),
                    reason: "failed to read model.lock.json".into(),
                };
            };
            let Ok(manifest) = serde_json::from_str::<ModelLockManifest>(&raw) else {
                return AutoMixStemRuntimeStatus {
                    ready: false,
                    python_path: Some(py.to_path_buf()),
                    worker_script: Some(worker.to_path_buf()),
                    models_dir: Some(m_dir.to_path_buf()),
                    reason: "invalid model.lock.json".into(),
                };
            };
            if let Err(err) = verify_model_lock_manifest(&manifest, m_dir) {
                return AutoMixStemRuntimeStatus {
                    ready: false,
                    python_path: Some(py.to_path_buf()),
                    worker_script: Some(worker.to_path_buf()),
                    models_dir: Some(m_dir.to_path_buf()),
                    reason: err.to_string(),
                };
            }
        }
        AutoMixStemRuntimeStatus {
            ready: true,
            python_path: Some(py.to_path_buf()),
            worker_script: Some(worker.to_path_buf()),
            models_dir: models_dir.map(Path::to_path_buf),
            reason: "ready".into(),
        }
    }
}

// =========================================================================
// Stem Separation Service & Cache Eviction (`AutoMixStemService`)
// =========================================================================

/// Computes remaining time budget in ms for Demucs stem separation (`stemBudgetMs`).
#[must_use]
pub fn stem_budget_ms(selection_start_seconds: f64, position_seconds: f64) -> f64 {
    let raw = (selection_start_seconds - position_seconds - 2.0) * 1000.0 - 20_000.0;
    if !raw.is_finite() {
        0.0
    } else {
        raw.clamp(0.0, 90_000.0)
    }
}

/// Computes total byte size of cached `.npy`/`.json` entries inside `cache_dir`.
pub fn stem_cache_bytes(cache_dir: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(cache_dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in rd.flatten() {
        if let Ok(meta) = entry.metadata()
            && meta.is_file()
        {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

/// Evicts orphan temp/json files and oldest `.npy`+`.json` pairs until `total <= budget_bytes`.
pub fn trim_stem_cache(cache_dir: &Path, budget_bytes: u64) -> TaeResult<u64> {
    if !cache_dir.is_dir() {
        return Ok(0);
    }
    for entry in fs::read_dir(cache_dir)?.flatten() {
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) == Some("tmp") {
            let _ = fs::remove_file(&p);
        } else if p.extension().and_then(|s| s.to_str()) == Some("json")
            && !p.with_extension("npy").is_file()
        {
            let _ = fs::remove_file(&p);
        }
    }
    let mut npy_entries: Vec<(SystemTime, String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(cache_dir)?.flatten() {
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) == Some("npy") {
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            npy_entries.push((mtime, name, p));
        }
    }
    npy_entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut total = stem_cache_bytes(cache_dir);
    for (_, _, npy_path) in npy_entries {
        if total <= budget_bytes {
            break;
        }
        for p in [npy_path.clone(), npy_path.with_extension("json")] {
            if let Ok(meta) = fs::metadata(&p) {
                let sz = meta.len();
                if fs::remove_file(&p).is_ok() {
                    total = total.saturating_sub(sz);
                }
            }
        }
    }
    Ok(total)
}

/// Removes all stem cache entries inside `cache_dir`.
pub fn clear_stem_cache(cache_dir: &Path) -> TaeResult<u64> {
    if !cache_dir.is_dir() {
        return Ok(0);
    }
    for entry in fs::read_dir(cache_dir)?.flatten() {
        let p = entry.path();
        if p.is_file() {
            let _ = fs::remove_file(&p);
        }
    }
    Ok(0)
}

/// Manages Python `worker.py` `request.json -> result.json` stem arrangement requests.
pub struct AutoMixStemService {
    detector: Arc<AutoMixStemDetector>,
    cache_directory: PathBuf,
    worker_directory: Option<PathBuf>,
    temporary_directory: PathBuf,
    enabled: AtomicBool,
    device: RwLock<String>,
    cache_mib: AtomicU32,
    busy: AtomicBool,
    directories: Mutex<HashSet<PathBuf>>,
}

impl AutoMixStemService {
    /// Creates a production stem service tied to `detector` and `cache_directory`.
    #[must_use]
    pub fn with_detector(
        detector: Arc<AutoMixStemDetector>,
        cache_directory: PathBuf,
        worker_directory: Option<PathBuf>,
        temporary_directory: PathBuf,
    ) -> Self {
        Self {
            detector,
            cache_directory,
            worker_directory,
            temporary_directory,
            enabled: AtomicBool::new(true),
            device: RwLock::new("auto".into()),
            cache_mib: AtomicU32::new(512),
            busy: AtomicBool::new(false),
            directories: Mutex::new(HashSet::new()),
        }
    }

    pub fn set_policy(&self, enabled: bool, device: &str, cache_mib: u32) {
        self.enabled.store(enabled, Ordering::Release);
        *self.device.write() = match device {
            "gpu" | "cpu" => device.to_string(),
            _ => "auto".to_string(),
        };
        let normalized_mib = match cache_mib {
            0 | 256 | 512 | 1024 | 2048 => cache_mib,
            _ => 512,
        };
        self.cache_mib.store(normalized_mib, Ordering::Release);
    }

    #[must_use]
    pub fn is_enabled_and_ready(&self) -> bool {
        if !self.enabled.load(Ordering::Acquire) {
            return false;
        }
        let dev = self.device.read().clone();
        self.detector.cached_capabilities().device_available(&dev)
    }

    #[must_use]
    pub fn cache_directory(&self) -> &Path {
        &self.cache_directory
    }

    /// Creates a tracked temp directory prefixed `twilight-automix-material-`.
    pub fn create_material_dir(&self) -> TaeResult<PathBuf> {
        fs::create_dir_all(&self.temporary_directory)?;
        let seq = MATERIAL_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = self.temporary_directory.join(format!(
            "twilight-automix-material-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir)?;
        let canonical = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        self.directories.lock().insert(canonical);
        Ok(dir)
    }

    pub fn release_material_dir(&self, dir: &Path) {
        let canonical = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let ok_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("twilight-automix-material-"));
        if ok_name && self.directories.lock().remove(&canonical) {
            let _ = fs::remove_dir_all(dir);
        }
    }

    /// Executes `worker.py <request.json>` and validates `result.json` + SHA-256 of mixed `.f32` outputs.
    pub fn prepare_stems(
        &self,
        selection: &AutoMixSelection,
        position_seconds: f64,
        cancel: Option<&AtomicBool>,
    ) -> TaeResult<Option<Value>> {
        if !self.enabled.load(Ordering::Acquire) {
            return Ok(None);
        }
        let device = self.device.read().clone();
        let caps = self.detector.cached_capabilities();
        let Some(pack) = caps.resolve_pack(&device).map(Path::to_path_buf) else {
            return Ok(None);
        };
        let Some(ref stem_dir_str) = selection.stem_directory else {
            return Ok(None);
        };
        if selection.inputs.len() != 2 || selection.channels > 2 || selection.channels == 0 {
            return Ok(None);
        }
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(TaeError::EngineOperation("stem_worker_busy".into()));
        }
        struct BusyGuard<'a>(&'a AtomicBool);
        impl Drop for BusyGuard<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _busy_guard = BusyGuard(&self.busy);

        let budget_ms = stem_budget_ms(selection.current_start_seconds, position_seconds);
        if budget_ms < 1000.0 {
            return Err(TaeError::EngineOperation("stem_budget_exhausted".into()));
        }
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            return Err(TaeError::Cancelled);
        }

        let directory = PathBuf::from(stem_dir_str);
        let canonical = fs::canonicalize(&directory).unwrap_or_else(|_| directory.clone());
        if !self.directories.lock().contains(&canonical) {
            return Err(TaeError::EngineOperation("invalid_material_ticket".into()));
        }

        let w_dir = self
            .worker_directory
            .clone()
            .or_else(resolve_automix_stems_resource_dir)
            .ok_or_else(|| TaeError::EngineOperation("stem_worker_unavailable".into()))?;
        let worker_py = w_dir.join("worker.py");
        let python_exe = pack.join("runtime").join("python.exe");
        if !worker_py.is_file() || !python_exe.is_file() {
            return Err(TaeError::EngineOperation("stem_worker_unavailable".into()));
        }
        validate_pack_layout(&pack).map_err(|r| TaeError::EngineOperation(r.into()))?;

        fs::create_dir_all(&self.cache_directory)?;
        for name in ["result.json", "current-mixed.f32", "next-mixed.f32"] {
            let _ = fs::remove_file(directory.join(name));
        }

        let run_id = generate_uuid_v4_string();
        let req_path = directory.join("request.json");
        let cache_budget_bytes = u64::from(self.cache_mib.load(Ordering::Acquire)) * 1024 * 1024;
        let req_payload = json!({
            "selection": selection,
            "runId": run_id,
            "device": device,
            "arrangementVersion": TWILIGHT_AUTOMIX_STEM_ARRANGEMENT_VERSION,
            "packDirectory": pack.to_string_lossy(),
            "cacheDirectory": self.cache_directory.to_string_lossy(),
            "cacheBudgetBytes": cache_budget_bytes,
        });
        fs::write(&req_path, serde_json::to_vec(&req_payload)?)?;

        let mut cmd = Command::new(&python_exe);
        cmd.arg(&worker_py)
            .arg(&req_path)
            .current_dir(&pack)
            .env("PYTHONNOUSERSITE", "1")
            .env("PYTHONUTF8", "1")
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("OPENBLAS_NUM_THREADS", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|_| TaeError::EngineOperation("stem_worker_unavailable".into()))?;
        let deadline = Instant::now() + Duration::from_millis(budget_ms.round() as u64);
        loop {
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                let _ = child.kill();
                let _ = child.wait();
                self.cleanup_failed_outputs(&directory);
                return Err(TaeError::Cancelled);
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    let _ = child.wait_with_output();
                    if !status.success() {
                        // Read result.json if worker wrote an error reason before exiting 1.
                        if let Ok(raw) = fs::read_to_string(directory.join("result.json"))
                            && raw.len() <= STEM_MAX_RESULT_JSON
                            && let Ok(val) = serde_json::from_str::<Value>(&raw)
                            && let Some(reason) = val.get("reason").and_then(Value::as_str)
                            && !reason.is_empty()
                        {
                            self.cleanup_failed_outputs(&directory);
                            return Err(TaeError::EngineOperation(reason.into()));
                        }
                        self.cleanup_failed_outputs(&directory);
                        return Err(TaeError::EngineOperation("stem_worker_failed".into()));
                    }
                    break;
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        self.cleanup_failed_outputs(&directory);
                        return Err(TaeError::EngineOperation("stem_timeout".into()));
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    self.cleanup_failed_outputs(&directory);
                    return Err(e.into());
                }
            }
        }

        let res_bytes = fs::read(directory.join("result.json"))?;
        if res_bytes.len() > STEM_MAX_RESULT_JSON {
            self.cleanup_failed_outputs(&directory);
            return Err(TaeError::EngineOperation("invalid_material_ticket".into()));
        }
        let result: Value = serde_json::from_slice(&res_bytes)?;
        if result.get("ok").and_then(Value::as_bool) != Some(true) {
            let reason = result
                .get("reason")
                .and_then(Value::as_str)
                .filter(|s| s.len() <= 80 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
                .unwrap_or("stem_worker_failed");
            self.cleanup_failed_outputs(&directory);
            return Err(TaeError::EngineOperation(reason.into()));
        }
        let stem_materials = result
            .get("stemMaterials")
            .ok_or_else(|| TaeError::EngineOperation("invalid_material_ticket".into()))?;
        if result.get("runId").and_then(Value::as_str) != Some(run_id.as_str())
            || stem_materials.get("selectionId").and_then(Value::as_u64) != Some(selection.selection_id)
            || stem_materials.get("version").and_then(Value::as_u64) != Some(2)
            || stem_materials.get("modelVersion").and_then(Value::as_str) != Some(STEM_MODEL_VERSION)
            || stem_materials.get("arrangementVersion").and_then(Value::as_str)
                != Some(TWILIGHT_AUTOMIX_STEM_ARRANGEMENT_VERSION)
        {
            self.cleanup_failed_outputs(&directory);
            return Err(TaeError::EngineOperation("invalid_material_ticket".into()));
        }

        for (deck, prefix) in ["current", "next"].into_iter().enumerate() {
            let mat = stem_materials
                .get(prefix)
                .ok_or_else(|| TaeError::EngineOperation("invalid_material_ticket".into()))?;
            let orig = &selection.inputs[deck];
            let expected_path = directory.join(format!("{prefix}-mixed.f32"));
            let mat_path_str = mat.get("path").and_then(Value::as_str).unwrap_or("");
            let mat_canonical =
                fs::canonicalize(mat_path_str).unwrap_or_else(|_| PathBuf::from(mat_path_str));
            let exp_canonical =
                fs::canonicalize(&expected_path).unwrap_or_else(|_| expected_path.clone());
            if mat.get("sourceIdentity").and_then(Value::as_str)
                != Some(orig.source_identity.as_str())
                || mat.get("origin").and_then(Value::as_u64) != Some(orig.origin)
                || mat.get("frames").and_then(Value::as_u64) != Some(orig.frames)
                || mat_canonical != exp_canonical
            {
                self.cleanup_failed_outputs(&directory);
                return Err(TaeError::EngineOperation("invalid_material_ticket".into()));
            }
            let expected_len = orig.frames * u64::from(selection.channels) * 4;
            let expected_sha = mat.get("sha256").and_then(Value::as_str).unwrap_or("");
            let actual_meta = fs::metadata(&expected_path)?;
            if actual_meta.len() != expected_len {
                self.cleanup_failed_outputs(&directory);
                return Err(TaeError::EngineOperation("material_digest_mismatch".into()));
            }
            let actual_sha = stream_sha256_256kib(&expected_path)?;
            if actual_sha != expected_sha {
                self.cleanup_failed_outputs(&directory);
                return Err(TaeError::EngineOperation("material_digest_mismatch".into()));
            }
        }

        // Sweep orphan `.tmp` files in cache dir.
        if let Ok(rd) = fs::read_dir(&self.cache_directory) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension().and_then(|s| s.to_str()) == Some("tmp") {
                    let _ = fs::remove_file(p);
                }
            }
        }

        Ok(Some(json!({ "stemMaterials": stem_materials.clone() })))
    }

    fn cleanup_failed_outputs(&self, directory: &Path) {
        for name in [
            "current-mixed.f32",
            "next-mixed.f32",
            "current-stems.tmp",
            "next-stems.tmp",
            "result.json",
            "request.json",
        ] {
            let _ = fs::remove_file(directory.join(name));
        }
        if let Ok(rd) = fs::read_dir(&self.cache_directory) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension().and_then(|s| s.to_str()) == Some("tmp") {
                    let _ = fs::remove_file(p);
                }
            }
        }
    }
}

// =========================================================================
// Stem Pack ZIP Installer (`AutoMixStemInstaller`)
// =========================================================================

/// Status of an interactive stem pack ZIP installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixStemInstallStatus {
    pub phase: String, // idle | selecting | checking | extracting | verifying | ready | cancelled | failed
    pub completed_bytes: u64,
    pub total_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>, // invalid_archive | invalid_pack | integrity | disk_space | runtime | io
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<AutoMixStemPackCapability>,
}

impl Default for AutoMixStemInstallStatus {
    fn default() -> Self {
        Self {
            phase: "idle".into(),
            completed_bytes: 0,
            total_bytes: 0,
            file_name: None,
            reason: None,
            capabilities: None,
        }
    }
}

impl AutoMixStemInstallStatus {
    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(
            self.phase.as_str(),
            "selecting" | "checking" | "extracting" | "verifying"
        )
    }
}

/// Validates a ZIP archive entry path against Electron `validateStemArchivePath` Windows security rules.
pub fn validate_stem_archive_path(name: &str) -> Result<(), &'static str> {
    if name.is_empty()
        || name.len() > 500
        || name.contains('\\')
        || name.contains(':')
        || name.chars().any(|c| (c as u32) < 32 || (c as u32) == 127)
    {
        return Err("invalid_archive");
    }
    let trimmed = name.strip_suffix('/').unwrap_or(name);
    for part in trimmed.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with('.')
            || part.ends_with(' ')
            || part
                .chars()
                .any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return Err("invalid_archive");
        }
        let stem = part.split('.').next().unwrap_or("");
        let lower = stem.to_ascii_lowercase();
        if matches!(lower.as_str(), "con" | "prn" | "aux" | "nul") {
            return Err("invalid_archive");
        }
        if let Some(rest) = lower.strip_prefix("com").or_else(|| lower.strip_prefix("lpt"))
            && rest.chars().count() == 1
            && let Some(ch) = rest.chars().next()
            && matches!(ch, '1'..='9' | '¹' | '²' | '³')
        {
            return Err("invalid_archive");
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct ZipEntryMeta {
    file_name: String,
    compression_method: u16,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    local_header_offset: u64,
}

fn read_u16_le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn read_u32_le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
fn read_u64_le(b: &[u8]) -> u64 {
    u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

fn parse_zip_central_directory(file: &mut File) -> Result<Vec<ZipEntryMeta>, &'static str> {
    let file_len = file.seek(SeekFrom::End(0)).map_err(|_| "io")?;
    if file_len < 22 {
        return Err("invalid_archive");
    }
    let search_len = file_len.min(65_557) as usize;
    file.seek(SeekFrom::End(-(search_len as i64)))
        .map_err(|_| "io")?;
    let mut tail = vec![0u8; search_len];
    file.read_exact(&mut tail).map_err(|_| "io")?;

    let max_eocd_pos = tail.len().checked_sub(22).ok_or("invalid_archive")?;
    let eocd_pos = (0..=max_eocd_pos)
        .rev()
        .find(|&i| &tail[i..i + 4] == b"PK\x05\x06")
        .ok_or("invalid_archive")?;

    let eocd = &tail[eocd_pos..];
    if eocd.len() < 22 {
        return Err("invalid_archive");
    }
    let cd_count_16 = read_u16_le(&eocd[10..12]);
    let cd_size_32 = read_u32_le(&eocd[12..16]);
    let cd_offset_32 = read_u32_le(&eocd[16..20]);

    let (cd_offset, cd_size, entry_count) = if cd_count_16 == u16::MAX
        || cd_size_32 == u32::MAX
        || cd_offset_32 == u32::MAX
    {
        if eocd_pos < 20 || &tail[eocd_pos - 20..eocd_pos - 16] != b"PK\x06\x07" {
            return Err("invalid_archive");
        }
        let loc_offset = read_u64_le(&tail[eocd_pos - 12..eocd_pos - 4]);
        file.seek(SeekFrom::Start(loc_offset))
            .map_err(|_| "invalid_archive")?;
        let mut z64 = [0u8; 56];
        file.read_exact(&mut z64).map_err(|_| "invalid_archive")?;
        if &z64[0..4] != b"PK\x06\x06" {
            return Err("invalid_archive");
        }
        (
            read_u64_le(&z64[48..56]),
            read_u64_le(&z64[40..48]),
            read_u64_le(&z64[32..40]),
        )
    } else {
        (u64::from(cd_offset_32), u64::from(cd_size_32), u64::from(cd_count_16))
    };

    let cd_end = cd_offset.checked_add(cd_size).ok_or("invalid_archive")?;
    if entry_count > STEM_ZIP_MAX_FILES as u64 || cd_end > file_len {
        return Err("invalid_archive");
    }
    let cd_size_usize = usize::try_from(cd_size).map_err(|_| "invalid_archive")?;
    file.seek(SeekFrom::Start(cd_offset))
        .map_err(|_| "invalid_archive")?;
    let mut cd_buf = vec![0u8; cd_size_usize];
    file.read_exact(&mut cd_buf).map_err(|_| "invalid_archive")?;

    let mut pos = 0usize;
    let mut entries = Vec::with_capacity(entry_count as usize);
    let mut names: HashMap<String, bool> = HashMap::new();
    let mut total_uncompressed = 0u64;

    while pos < cd_buf.len() {
        if pos + 46 > cd_buf.len() || &cd_buf[pos..pos + 4] != b"PK\x01\x02" {
            return Err("invalid_archive");
        }
        let flags = read_u16_le(&cd_buf[pos + 8..pos + 10]);
        let method = read_u16_le(&cd_buf[pos + 10..pos + 12]);
        let crc32 = read_u32_le(&cd_buf[pos + 16..pos + 20]);
        let mut comp_sz = u64::from(read_u32_le(&cd_buf[pos + 20..pos + 24]));
        let mut uncomp_sz = u64::from(read_u32_le(&cd_buf[pos + 24..pos + 28]));
        let name_len = usize::from(read_u16_le(&cd_buf[pos + 28..pos + 30]));
        let extra_len = usize::from(read_u16_le(&cd_buf[pos + 30..pos + 32]));
        let comment_len = usize::from(read_u16_le(&cd_buf[pos + 32..pos + 34]));
        let external_attrs = read_u32_le(&cd_buf[pos + 38..pos + 42]);
        let mut lfh_offset = u64::from(read_u32_le(&cd_buf[pos + 42..pos + 46]));

        let name_start = pos + 46;
        let extra_start = name_start + name_len;
        let next_pos = extra_start + extra_len + comment_len;
        if next_pos > cd_buf.len() {
            return Err("invalid_archive");
        }
        let file_name =
            std::str::from_utf8(&cd_buf[name_start..extra_start]).map_err(|_| "invalid_archive")?;
        if extra_len > 0 {
            let mut ep = extra_start;
            let extra_end = extra_start + extra_len;
            while ep + 4 <= extra_end {
                let tag = read_u16_le(&cd_buf[ep..ep + 2]);
                let len = usize::from(read_u16_le(&cd_buf[ep + 2..ep + 4]));
                ep += 4;
                if ep + len > extra_end {
                    return Err("invalid_archive");
                }
                if tag == 0x0001 {
                    let mut zp = ep;
                    if uncomp_sz == u64::from(u32::MAX) && zp + 8 <= ep + len {
                        uncomp_sz = read_u64_le(&cd_buf[zp..zp + 8]);
                        zp += 8;
                    }
                    if comp_sz == u64::from(u32::MAX) && zp + 8 <= ep + len {
                        comp_sz = read_u64_le(&cd_buf[zp..zp + 8]);
                        zp += 8;
                    }
                    if lfh_offset == u64::from(u32::MAX) && zp + 8 <= ep + len {
                        lfh_offset = read_u64_le(&cd_buf[zp..zp + 8]);
                    }
                }
                ep += len;
            }
        }

        validate_stem_archive_path(file_name)?;
        let is_dir = file_name.ends_with('/');
        let mode = (external_attrs >> 16) & 0xf000;
        if mode != 0 && mode != if is_dir { 0x4000 } else { 0x8000 } {
            return Err("invalid_archive");
        }
        if (flags & 1) != 0 || !matches!(method, 0 | 8 | 14) {
            return Err("invalid_archive");
        }
        let key = file_name.trim_end_matches('/').to_ascii_lowercase();
        if names.contains_key(&key) {
            return Err("invalid_archive");
        }
        names.insert(key, is_dir);
        if uncomp_sz > STEM_ZIP_MAX_ENTRY_BYTES {
            return Err("invalid_archive");
        }
        total_uncompressed = total_uncompressed
            .checked_add(uncomp_sz)
            .ok_or("invalid_archive")?;
        if total_uncompressed > STEM_ZIP_MAX_BYTES || entries.len() >= STEM_ZIP_MAX_FILES {
            return Err("invalid_archive");
        }

        entries.push(ZipEntryMeta {
            file_name: file_name.to_string(),
            compression_method: method,
            crc32,
            compressed_size: comp_sz,
            uncompressed_size: uncomp_sz,
            local_header_offset: lfh_offset,
        });
        pos = next_pos;
    }

    // Reject file-as-parent-directory collisions.
    for name in names.keys() {
        let mut cursor = name.as_str();
        while let Some((parent, _)) = cursor.rsplit_once('/') {
            if names.get(parent) == Some(&false) {
                return Err("invalid_archive");
            }
            cursor = parent;
        }
    }
    Ok(entries)
}

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    crc = !crc;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

// Minimal self-contained RFC 1951 DEFLATE decompressor (stored + fixed + dynamic Huffman).
struct BitReader<R: Read> {
    reader: R,
    buf: [u8; 8192],
    pos: usize,
    len: usize,
    bit_buf: u64,
    bit_cnt: u8,
}

impl<R: Read> BitReader<R> {
    fn new(reader: R) -> Self {
        Self {
            reader,
            buf: [0u8; 8192],
            pos: 0,
            len: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn read_byte(&mut self) -> Result<u8, &'static str> {
        if self.pos >= self.len {
            self.len = self.reader.read(&mut self.buf).map_err(|_| "io")?;
            self.pos = 0;
            if self.len == 0 {
                return Err("integrity");
            }
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(b)
    }

    fn ensure(&mut self, n: u8) -> Result<(), &'static str> {
        while self.bit_cnt < n {
            let b = self.read_byte()?;
            self.bit_buf |= u64::from(b) << self.bit_cnt;
            self.bit_cnt += 8;
        }
        Ok(())
    }

    fn read_bits(&mut self, n: u8) -> Result<u32, &'static str> {
        if n == 0 {
            return Ok(0);
        }
        self.ensure(n)?;
        let val = (self.bit_buf & ((1u64 << n) - 1)) as u32;
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop_bits = self.bit_cnt & 7;
        self.bit_buf >>= drop_bits;
        self.bit_cnt -= drop_bits;
    }

    fn read_aligned_bytes(&mut self, dst: &mut [u8]) -> Result<(), &'static str> {
        self.align_byte();
        let mut idx = 0;
        while idx < dst.len() && self.bit_cnt >= 8 {
            dst[idx] = (self.bit_buf & 0xff) as u8;
            self.bit_buf >>= 8;
            self.bit_cnt -= 8;
            idx += 1;
        }
        while idx < dst.len() {
            let avail = self.len - self.pos;
            if avail > 0 {
                let take = avail.min(dst.len() - idx);
                dst[idx..idx + take].copy_from_slice(&self.buf[self.pos..self.pos + take]);
                self.pos += take;
                idx += take;
            } else {
                let n = self.reader.read(&mut dst[idx..]).map_err(|_| "io")?;
                if n == 0 {
                    return Err("integrity");
                }
                idx += n;
            }
        }
        Ok(())
    }
}

struct HuffTable {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTable {
    fn from_lengths(lengths: &[u8]) -> Result<Self, &'static str> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return Err("integrity");
            }
            if len > 0 {
                counts[usize::from(len)] += 1;
            }
        }
        let mut offsets = [0u16; 16];
        let mut sum = 0u16;
        for bits in 1..16 {
            offsets[bits] = sum;
            sum += counts[bits];
        }
        let mut symbols = vec![0u16; sum as usize];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = offsets[usize::from(len)] as usize;
                offsets[usize::from(len)] += 1;
                symbols[idx] = sym as u16;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode<R: Read>(&self, br: &mut BitReader<R>) -> Result<u16, &'static str> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for len in 1..16 {
            code |= br.read_bits(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("integrity")
    }
}

fn inflate_stream<R: Read, F: FnMut(&[u8]) -> Result<(), &'static str>>(
    reader: R,
    mut on_chunk: F,
) -> Result<(), &'static str> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];

    let mut br = BitReader::new(reader);
    let mut window = vec![0u8; 65_536];
    let mut win_pos = 0usize;
    let mut out_buf = Vec::with_capacity(32_768);

    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                let mut hdr = [0u8; 4];
                br.read_aligned_bytes(&mut hdr)?;
                let len = read_u16_le(&hdr[0..2]);
                let nlen = read_u16_le(&hdr[2..4]);
                if len != !nlen {
                    return Err("integrity");
                }
                let mut raw = vec![0u8; usize::from(len)];
                br.read_aligned_bytes(&mut raw)?;
                for &b in &raw {
                    window[win_pos & 0x7fff] = b;
                    win_pos += 1;
                }
                on_chunk(&raw)?;
            }
            1 | 2 => {
                let (lit_tbl, dist_tbl) = if btype == 1 {
                    let mut lit_lens = vec![0u8; 288];
                    lit_lens[0..144].fill(8);
                    lit_lens[144..256].fill(9);
                    lit_lens[256..280].fill(7);
                    lit_lens[280..288].fill(8);
                    let dist_lens = vec![5u8; 32];
                    (
                        HuffTable::from_lengths(&lit_lens)?,
                        HuffTable::from_lengths(&dist_lens)?,
                    )
                } else {
                    let hlit = br.read_bits(5)? as usize + 257;
                    let hdist = br.read_bits(5)? as usize + 1;
                    let hclen = br.read_bits(4)? as usize + 4;
                    let mut cl_lens = [0u8; 19];
                    for i in 0..hclen {
                        cl_lens[CL_ORDER[i]] = br.read_bits(3)? as u8;
                    }
                    let cl_tbl = HuffTable::from_lengths(&cl_lens)?;
                    let total = hlit + hdist;
                    let mut lens = Vec::with_capacity(total);
                    while lens.len() < total {
                        let sym = cl_tbl.decode(&mut br)?;
                        match sym {
                            0..=15 => lens.push(sym as u8),
                            16 => {
                                let prev = *lens.last().ok_or("integrity")?;
                                let rep = br.read_bits(2)? as usize + 3;
                                for _ in 0..rep {
                                    lens.push(prev);
                                }
                            }
                            17 => {
                                let rep = br.read_bits(3)? as usize + 3;
                                lens.resize(lens.len() + rep, 0);
                            }
                            18 => {
                                let rep = br.read_bits(7)? as usize + 11;
                                lens.resize(lens.len() + rep, 0);
                            }
                            _ => return Err("integrity"),
                        }
                    }
                    if lens.len() != total {
                        return Err("integrity");
                    }
                    (
                        HuffTable::from_lengths(&lens[..hlit])?,
                        HuffTable::from_lengths(&lens[hlit..])?,
                    )
                };

                loop {
                    let sym = lit_tbl.decode(&mut br)?;
                    if sym < 256 {
                        let b = sym as u8;
                        window[win_pos & 0x7fff] = b;
                        win_pos += 1;
                        out_buf.push(b);
                    } else if sym == 256 {
                        break;
                    } else {
                        let lidx = usize::from(sym - 257);
                        if lidx >= 29 {
                            return Err("integrity");
                        }
                        let length = usize::from(LEN_BASE[lidx])
                            + br.read_bits(LEN_EXTRA[lidx])? as usize;
                        let dsym = dist_tbl.decode(&mut br)? as usize;
                        if dsym >= 30 {
                            return Err("integrity");
                        }
                        let dist = usize::from(DIST_BASE[dsym])
                            + br.read_bits(DIST_EXTRA[dsym])? as usize;
                        if dist == 0 || dist > 32_768 || dist > win_pos {
                            return Err("integrity");
                        }
                        for _ in 0..length {
                            let b = window[(win_pos - dist) & 0x7fff];
                            window[win_pos & 0x7fff] = b;
                            win_pos += 1;
                            out_buf.push(b);
                        }
                    }
                    if out_buf.len() >= 16_384 {
                        on_chunk(&out_buf)?;
                        out_buf.clear();
                    }
                }
                if !out_buf.is_empty() {
                    on_chunk(&out_buf)?;
                    out_buf.clear();
                }
            }
            _ => return Err("invalid_archive"),
        }
        if bfinal != 0 {
            break;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn available_disk_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut avail = 0u64;
    let mut total = 0u64;
    let mut free = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free)
    };
    if ok != 0 { Some(avail) } else { None }
}

#[cfg(not(windows))]
fn available_disk_bytes(_path: &Path) -> Option<u64> {
    None
}

/// Thread-safe interactive stem pack ZIP installer (`AutoMixStemInstaller`).
pub struct AutoMixStemInstaller {
    user_data_root: PathBuf,
    worker_dir: Option<PathBuf>,
    detector: Arc<AutoMixStemDetector>,
    state: Mutex<AutoMixStemInstallStatus>,
    cancel_flag: Mutex<Option<Arc<AtomicBool>>>,
    active_child: Mutex<Option<Arc<Mutex<Option<Child>>>>>,
    stopped: AtomicBool,
}

impl AutoMixStemInstaller {
    #[must_use]
    pub fn new(
        user_data_root: PathBuf,
        worker_dir: Option<PathBuf>,
        detector: Arc<AutoMixStemDetector>,
    ) -> Self {
        Self {
            user_data_root,
            worker_dir,
            detector,
            state: Mutex::new(AutoMixStemInstallStatus::default()),
            cancel_flag: Mutex::new(None),
            active_child: Mutex::new(None),
            stopped: AtomicBool::new(false),
        }
    }

    #[must_use]
    pub fn status(&self) -> AutoMixStemInstallStatus {
        self.state.lock().clone()
    }

    pub fn dismiss(&self) {
        let mut st = self.state.lock();
        if !st.is_busy() {
            *st = AutoMixStemInstallStatus::default();
        }
    }

    pub fn cancel(&self) -> AutoMixStemInstallStatus {
        if let Some(flag) = self.cancel_flag.lock().as_ref() {
            flag.store(true, Ordering::Release);
        }
        if let Some(child_arc) = self.active_child.lock().as_ref()
            && let Some(child) = child_arc.lock().as_mut()
        {
            let _ = child.kill();
        }
        self.status()
    }

    /// Starts background ZIP installation and returns immediately without blocking the caller.
    pub fn start_install(
        self: &Arc<Self>,
        archive_path: PathBuf,
        on_complete: Option<Box<dyn FnOnce(&AutoMixStemInstallStatus) + Send>>,
    ) -> AutoMixStemInstallStatus {
        if self.stopped.load(Ordering::Acquire) {
            return AutoMixStemInstallStatus {
                phase: "failed".into(),
                reason: Some("io".into()),
                ..Default::default()
            };
        }
        {
            let mut st = self.state.lock();
            if st.is_busy() {
                return st.clone();
            }
            *st = AutoMixStemInstallStatus {
                phase: "checking".into(),
                completed_bytes: 0,
                total_bytes: 0,
                file_name: archive_path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned()),
                reason: None,
                capabilities: None,
            };
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *self.cancel_flag.lock() = Some(Arc::clone(&cancel));
        let me = Arc::clone(self);
        if std::thread::Builder::new()
            .name("twilight-stem-installer".into())
            .spawn(move || {
                let final_status = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || me.perform_install_sync(&archive_path, &cancel, None, None),
                )) {
                    Ok(status) => status,
                    Err(_) => {
                        let mut st = me.state.lock();
                        st.phase = "failed".into();
                        st.reason = Some("io".into());
                        let cloned = st.clone();
                        drop(st);
                        *me.cancel_flag.lock() = None;
                        *me.active_child.lock() = None;
                        cloned
                    }
                };
                if let Some(cb) = on_complete {
                    cb(&final_status);
                }
            })
            .is_err()
        {
            let mut st = self.state.lock();
            st.phase = "failed".into();
            st.reason = Some("io".into());
            *self.cancel_flag.lock() = None;
        }
        self.status()
    }

    /// Synchronous installation entry point (for unit tests and background worker).
    pub fn perform_install_sync(
        &self,
        archive_path: &Path,
        cancel: &AtomicBool,
        checkpoint_override: Option<&str>,
        skip_probe_for_test: Option<AutoMixStemPackCapability>,
    ) -> AutoMixStemInstallStatus {
        {
            let mut st = self.state.lock();
            st.phase = "checking".into();
            st.completed_bytes = 0;
            st.total_bytes = 0;
            st.file_name = archive_path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned());
            st.reason = None;
            st.capabilities = None;
        }
        let res = self.run_install_inner(
            archive_path,
            cancel,
            checkpoint_override,
            skip_probe_for_test,
        );
        let final_status = match res {
            Ok(cap) => {
                let mut st = self.state.lock();
                st.phase = "ready".into();
                st.reason = None;
                st.capabilities = Some(cap);
                st.clone()
            }
            Err(why) => {
                let mut st = self.state.lock();
                if cancel.load(Ordering::Acquire) {
                    st.phase = "cancelled".into();
                    st.reason = None;
                } else {
                    st.phase = "failed".into();
                    st.reason = Some(why.to_string());
                }
                st.clone()
            }
        };
        *self.cancel_flag.lock() = None;
        *self.active_child.lock() = None;
        final_status
    }

    fn run_install_inner(
        &self,
        archive_path: &Path,
        cancel: &AtomicBool,
        checkpoint_override: Option<&str>,
        skip_probe_for_test: Option<AutoMixStemPackCapability>,
    ) -> Result<AutoMixStemPackCapability, &'static str> {
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled");
        }
        let ext_ok = archive_path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("zip"));
        if !ext_ok || !archive_path.is_file() {
            return Err("invalid_archive");
        }

        let mut zip_file = File::open(archive_path).map_err(|_| "io")?;
        let entries = parse_zip_central_directory(&mut zip_file)?;

        let required = [
            "manifest.json",
            "model.lock.json",
            "runtime/python.exe",
            STEM_MODEL_REL_PATH,
        ];
        let roots: Vec<String> = entries
            .iter()
            .filter(|e| e.file_name == "manifest.json" || e.file_name.ends_with("/manifest.json"))
            .map(|e| e.file_name[..e.file_name.len() - "manifest.json".len()].to_string())
            .filter(|prefix| {
                required.iter().all(|req| {
                    let target = format!("{prefix}{req}");
                    entries.iter().any(|e| e.file_name == target)
                })
            })
            .collect();
        if roots.len() != 1 {
            return Err("invalid_pack");
        }
        let prefix = &roots[0];
        let files: Vec<&ZipEntryMeta> = entries
            .iter()
            .filter(|e| e.file_name.starts_with(prefix) && !e.file_name.ends_with('/'))
            .collect();
        let total_bytes: u64 = files.iter().map(|e| e.uncompressed_size).sum();
        for e in &files {
            let rel = &e.file_name[prefix.len()..];
            if matches!(rel, "manifest.json" | "model.lock.json" | "package-files.json")
                && e.uncompressed_size > STEM_ZIP_MAX_METADATA_BYTES
            {
                return Err("invalid_pack");
            }
        }
        self.state.lock().total_bytes = total_bytes;

        let packs_root = self.user_data_root.join("automix-stem-packs");
        fs::create_dir_all(&packs_root).map_err(|_| "io")?;
        if let Some(avail) = available_disk_bytes(&packs_root)
            && avail < total_bytes.saturating_add(STEM_DISK_RESERVE_BYTES)
        {
            return Err("disk_space");
        }
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled");
        }

        struct CleanupDir(Option<PathBuf>);
        impl Drop for CleanupDir {
            fn drop(&mut self) {
                if let Some(d) = self.0.take() {
                    let _ = fs::remove_dir_all(d);
                }
            }
        }
        let seq = MATERIAL_SEQ.fetch_add(1, Ordering::Relaxed);
        let staging_path = packs_root.join(format!(".install-{}-{seq}", std::process::id()));
        fs::create_dir_all(&staging_path).map_err(|_| "io")?;
        let mut staging_guard = CleanupDir(Some(staging_path.clone()));
        let mut unpublished_guard = CleanupDir(None);

        self.state.lock().phase = "extracting".into();
        let mut hashes: HashMap<String, (u64, String)> = HashMap::new();

        for entry in files {
            if cancel.load(Ordering::Acquire) {
                return Err("cancelled");
            }
            let rel = &entry.file_name[prefix.len()..];
            let dest = staging_path.join(rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|_| "io")?;
            }
            // Read local file header to find exact compressed data start.
            zip_file
                .seek(SeekFrom::Start(entry.local_header_offset))
                .map_err(|_| "invalid_archive")?;
            let mut lfh = [0u8; 30];
            zip_file.read_exact(&mut lfh).map_err(|_| "invalid_archive")?;
            if &lfh[0..4] != b"PK\x03\x04" {
                return Err("invalid_archive");
            }
            let lfh_name_len = u64::from(read_u16_le(&lfh[26..28]));
            let lfh_extra_len = u64::from(read_u16_le(&lfh[28..30]));
            let data_offset = entry
                .local_header_offset
                .checked_add(30)
                .and_then(|v| v.checked_add(lfh_name_len))
                .and_then(|v| v.checked_add(lfh_extra_len))
                .ok_or("invalid_archive")?;
            data_offset
                .checked_add(entry.compressed_size)
                .ok_or("invalid_archive")?;
            zip_file
                .seek(SeekFrom::Start(data_offset))
                .map_err(|_| "invalid_archive")?;
            let mut comp_reader = (&mut zip_file).take(entry.compressed_size);

            let mut out_file = File::create(&dest).map_err(|_| "io")?;
            let mut hasher = Sha256::new();
            let mut crc = 0u32;
            let mut written = 0u64;

            let mut write_chunk = |chunk: &[u8]| -> Result<(), &'static str> {
                if cancel.load(Ordering::Acquire) {
                    return Err("cancelled");
                }
                written = written
                    .checked_add(chunk.len() as u64)
                    .ok_or("invalid_archive")?;
                if written > entry.uncompressed_size {
                    return Err("invalid_archive");
                }
                out_file.write_all(chunk).map_err(|_| "io")?;
                hasher.update(chunk);
                crc = crc32_update(crc, chunk);
                self.state.lock().completed_bytes += chunk.len() as u64;
                Ok(())
            };

            match entry.compression_method {
                0 => {
                    let mut buf = vec![0u8; 64 * 1024];
                    loop {
                        let n = comp_reader.read(&mut buf).map_err(|_| "io")?;
                        if n == 0 {
                            break;
                        }
                        write_chunk(&buf[..n])?;
                    }
                }
                8 => {
                    inflate_stream(&mut comp_reader, &mut write_chunk)?;
                }
                14 => {
                    self.decode_lzma_entry(
                        &mut comp_reader,
                        entry.uncompressed_size,
                        cancel,
                        &mut write_chunk,
                    )?;
                }
                _ => return Err("invalid_archive"),
            }
            drop(out_file);

            if written != entry.uncompressed_size || crc != entry.crc32 {
                return Err("integrity");
            }
            hashes.insert(rel.to_string(), (written, hex_lower(&hasher.finalize())));
        }

        self.state.lock().phase = "verifying".into();
        let manifest_raw = fs::read_to_string(staging_path.join("manifest.json")).map_err(|_| "invalid_pack")?;
        let lock_raw = fs::read_to_string(staging_path.join("model.lock.json")).map_err(|_| "invalid_pack")?;
        let manifest: StemPackManifest =
            serde_json::from_str(&manifest_raw).map_err(|_| "invalid_pack")?;
        let lock: ModelLockManifest =
            serde_json::from_str(&lock_raw).map_err(|_| "invalid_pack")?;
        let expected_ckpt = checkpoint_override.unwrap_or(STEM_CHECKPOINT_SHA256);

        if manifest.model_version != STEM_MODEL_VERSION
            || lock.model_version != STEM_MODEL_VERSION
            || manifest.checkpoint_sha256 != expected_ckpt
            || lock.checkpoint_sha256 != expected_ckpt
            || manifest
                .python
                .as_deref()
                .is_some_and(|p| p != "runtime/python.exe")
            || manifest
                .checkpoint
                .as_deref()
                .is_some_and(|c| c != STEM_MODEL_REL_PATH)
        {
            return Err("invalid_pack");
        }
        if hashes
            .get(STEM_MODEL_REL_PATH)
            .map(|(_, s)| s.as_str())
            != Some(expected_ckpt)
        {
            return Err("integrity");
        }

        if hashes.contains_key("package-files.json") {
            let inv_raw = fs::read_to_string(staging_path.join("package-files.json"))
                .map_err(|_| "invalid_pack")?;
            let inv_val: Value = serde_json::from_str(&inv_raw).map_err(|_| "invalid_pack")?;
            let inv_files = inv_val
                .get("files")
                .and_then(Value::as_object)
                .ok_or("invalid_pack")?;
            for (name, expected_val) in inv_files {
                let exp_bytes = expected_val
                    .get("bytes")
                    .and_then(Value::as_u64)
                    .ok_or("integrity")?;
                let exp_sha = expected_val
                    .get("sha256")
                    .and_then(Value::as_str)
                    .ok_or("integrity")?;
                let Some((act_bytes, act_sha)) = hashes.get(name) else {
                    return Err("integrity");
                };
                if *act_bytes != exp_bytes || act_sha != exp_sha {
                    return Err("integrity");
                }
            }
            for name in hashes.keys() {
                if (name.starts_with("runtime/") || name.starts_with("models/"))
                    && !inv_files.contains_key(name)
                {
                    return Err("integrity");
                }
            }
        }
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled");
        }

        // Content-addressed 24-hex-char directory matching Electron.
        let mut sorted: Vec<(&String, &(u64, String))> = hashes.iter().collect();
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        let id_payload: Vec<Value> = sorted
            .iter()
            .map(|(name, (bytes, sha))| json!([name, { "bytes": bytes, "sha256": sha }]))
            .collect();
        let pack_id = &sha256_hex_bytes(Value::Array(id_payload).to_string().as_bytes())[..24];
        let destination = packs_root.join(pack_id);

        match fs::rename(&staging_path, &destination) {
            Ok(()) => {
                staging_guard.0 = None;
                unpublished_guard.0 = Some(destination.clone());
            }
            Err(_) => {
                if !destination.is_dir() {
                    return Err("io");
                }
                for (name, (exp_bytes, exp_sha)) in &hashes {
                    if cancel.load(Ordering::Acquire) {
                        return Err("cancelled");
                    }
                    let existing_file = destination.join(name);
                    let meta = fs::metadata(&existing_file).map_err(|_| "integrity")?;
                    if meta.len() != *exp_bytes {
                        return Err("integrity");
                    }
                    let actual_sha = stream_sha256_256kib(&existing_file).map_err(|_| "integrity")?;
                    if &actual_sha != exp_sha {
                        return Err("integrity");
                    }
                }
            }
        }
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled");
        }

        let capability = match skip_probe_for_test {
            Some(cap) => AutoMixStemPackCapability {
                directory: destination.clone(),
                ..cap
            },
            None => run_stem_probe(&destination, self.worker_dir.as_deref(), Some(cancel))
                .map_err(|_| "runtime")?,
        };
        if !capability.cpu {
            return Err("runtime");
        }
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled");
        }

        let mut next_ids = vec![pack_id.to_string()];
        for prev in read_managed_pack_ids(&packs_root) {
            if prev != pack_id && next_ids.len() < 16 {
                next_ids.push(prev);
            }
        }
        let active_bytes = serde_json::to_vec(&next_ids).map_err(|_| "io")?;
        write_atomic_bytes(&packs_root.join("active.json"), &active_bytes).map_err(|_| "io")?;
        unpublished_guard.0 = None;

        // Refresh detector capabilities immediately.
        let mut packs = vec![capability.clone()];
        for existing in self.detector.cached_capabilities().packs {
            if existing.directory != capability.directory {
                packs.push(existing);
            }
        }
        self.detector.set_cached_capabilities(AutoMixStemCapabilities {
            status: "ready".into(),
            cpu: packs.iter().any(|p| p.cpu),
            gpu: packs.iter().any(|p| p.gpu),
            packs,
            reason: None,
        });

        Ok(capability)
    }

    fn decode_lzma_entry(
        &self,
        comp_reader: &mut (dyn Read + Send),
        uncompressed_size: u64,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let seven_zip = resolve_7za_exe().ok_or("runtime")?;
        let mut prefix = [0u8; 9];
        comp_reader
            .read_exact(&mut prefix)
            .map_err(|_| "integrity")?;
        if read_u16_le(&prefix[2..4]) != 5
            || prefix[4] >= 225
            || read_u32_le(&prefix[5..9]) > 128 * 1024 * 1024
        {
            return Err("invalid_archive");
        }
        let mut header = [0u8; 13];
        header[..5].copy_from_slice(&prefix[4..9]);
        header[5..13].copy_from_slice(&uncompressed_size.to_le_bytes());

        let mut cmd = Command::new(&seven_zip);
        cmd.args(["x", "-tlzma", "-si", "-so", "-bd"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|_| "runtime")?;
        let child_stdin = child.stdin.take().ok_or("runtime")?;
        let mut child_stdout = child.stdout.take().ok_or("runtime")?;

        let child_slot = Arc::new(Mutex::new(Some(child)));
        *self.active_child.lock() = Some(Arc::clone(&child_slot));

        // Stream stdin on a scoped background thread while streaming stdout so pipes never deadlock
        // and large entries never buffer fully in RAM.
        let loop_res: Result<(), &'static str> = std::thread::scope(|scope| {
            let writer = scope.spawn(|| -> Result<(), &'static str> {
                let mut stdin = child_stdin;
                if stdin.write_all(&header).is_err() {
                    return Ok(());
                }
                let mut buf = [0u8; 64 * 1024];
                loop {
                    if cancel.load(Ordering::Acquire) {
                        break;
                    }
                    let n = comp_reader.read(&mut buf).map_err(|_| "io")?;
                    if n == 0 {
                        break;
                    }
                    if stdin.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = stdin.flush();
                drop(stdin);
                Ok(())
            });

            let deadline = Instant::now() + STEM_LZMA_TIMEOUT;
            let mut out_buf = vec![0u8; 64 * 1024];
            let mut read_err: Option<&'static str> = None;
            loop {
                if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
                    read_err = Some(if cancel.load(Ordering::Acquire) {
                        "cancelled"
                    } else {
                        "integrity"
                    });
                    break;
                }
                match child_stdout.read(&mut out_buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Err(e) = on_chunk(&out_buf[..n]) {
                            read_err = Some(e);
                            break;
                        }
                    }
                    Err(_) => {
                        read_err = Some("integrity");
                        break;
                    }
                }
            }
            if let Some(err) = read_err {
                if let Some(c) = child_slot.lock().as_mut() {
                    let _ = c.kill();
                }
                let _ = writer.join();
                if let Some(mut c) = child_slot.lock().take() {
                    let _ = c.wait();
                }
                return Err(err);
            }
            match writer.join() {
                Ok(Ok(())) => Ok(()),
                Ok(Err(err)) => {
                    if let Some(c) = child_slot.lock().as_mut() {
                        let _ = c.kill();
                    }
                    if let Some(mut c) = child_slot.lock().take() {
                        let _ = c.wait();
                    }
                    Err(err)
                }
                Err(_) => {
                    if let Some(c) = child_slot.lock().as_mut() {
                        let _ = c.kill();
                    }
                    if let Some(mut c) = child_slot.lock().take() {
                        let _ = c.wait();
                    }
                    Err("io")
                }
            }
        });
        loop_res?;
        let status = child_slot
            .lock()
            .take()
            .ok_or("runtime")?
            .wait()
            .map_err(|_| "runtime")?;
        if !status.success() {
            return Err("integrity");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    #[cfg(unix)]
    #[test]
    fn decoder_requires_executable_and_prefers_7zz() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("decoder");
        let preferred = dir.join("7zz");
        let alternate = dir.join("7z");
        fs::write(&preferred, "").unwrap();
        fs::write(&alternate, "").unwrap();
        fs::set_permissions(&alternate, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(decoder_in(&dir), Some(alternate));
        fs::set_permissions(&preferred, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(decoder_in(&dir), Some(preferred));
        fs::remove_dir_all(dir).unwrap();
    }

    fn temp_dir(prefix: &str) -> PathBuf {
        let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tae_{prefix}_{}_{}", std::process::id(), id));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_valid_window_features(
        source_identity: &str,
        start: f64,
        end: f64,
        duration: f64,
        complete: bool,
    ) -> AutoMixFeatures {
        let frames = (((end - start) * 50.0).round() as usize).max(1);
        AutoMixFeatures {
            ok: true,
            algorithm: "Twilight AutoMix".into(),
            model_version: TWILIGHT_AUTOMIX_MODEL_VERSION.into(),
            source_identity: source_identity.into(),
            coverage: crate::types::AutoMixWindowCoverage {
                start_seconds: start,
                end_seconds: end,
                duration_seconds: duration,
                complete,
            },
            bpm: 120.0,
            tempo_confidence: 0.9,
            rms_db: -12.0,
            peak: 0.8,
            key: 5,
            key_confidence: 0.75,
            beats: vec![start + 0.5, start + 1.0],
            downbeats: vec![start + 0.5],
            voice: vec![crate::types::AutoMixVoiceSegment {
                start_seconds: start,
                end_seconds: end,
                probability: 0.1,
                music: 0.9,
            }],
            frame_db: vec![-12.0; frames],
            frame_peak: vec![0.8; frames],
            available: true,
            ..Default::default()
        }
    }

    fn write_test_zip(zip_path: &Path, files: &[(&str, &[u8])]) {
        let mut f = File::create(zip_path).unwrap();
        let mut cd = Vec::new();
        let mut offset = 0u64;
        for (name, data) in files {
            let crc = crc32_update(0, data);
            let name_bytes = name.as_bytes();
            let mut lfh = Vec::new();
            lfh.extend_from_slice(b"PK\x03\x04");
            lfh.extend_from_slice(&20u16.to_le_bytes());
            lfh.extend_from_slice(&0u16.to_le_bytes());
            lfh.extend_from_slice(&0u16.to_le_bytes()); // stored
            lfh.extend_from_slice(&0u16.to_le_bytes());
            lfh.extend_from_slice(&0u16.to_le_bytes());
            lfh.extend_from_slice(&crc.to_le_bytes());
            lfh.extend_from_slice(&(data.len() as u32).to_le_bytes());
            lfh.extend_from_slice(&(data.len() as u32).to_le_bytes());
            lfh.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            lfh.extend_from_slice(&0u16.to_le_bytes());
            lfh.extend_from_slice(name_bytes);
            f.write_all(&lfh).unwrap();
            f.write_all(data).unwrap();

            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&0x031eu16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&(0x81a4u32 << 16).to_le_bytes());
            cd.extend_from_slice(&(offset as u32).to_le_bytes());
            cd.extend_from_slice(name_bytes);

            offset += lfh.len() as u64 + data.len() as u64;
        }
        let cd_offset = offset;
        let cd_size = cd.len() as u32;
        f.write_all(&cd).unwrap();
        let mut eocd = Vec::new();
        eocd.extend_from_slice(b"PK\x05\x06");
        eocd.extend_from_slice(&0u16.to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes());
        eocd.extend_from_slice(&(files.len() as u16).to_le_bytes());
        eocd.extend_from_slice(&(files.len() as u16).to_le_bytes());
        eocd.extend_from_slice(&cd_size.to_le_bytes());
        eocd.extend_from_slice(&(cd_offset as u32).to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes());
        f.write_all(&eocd).unwrap();
    }

    #[test]
    fn runtime_path_validator_rejects_unc_and_traversal() {
        assert!(validate_safe_runtime_path(Path::new(r"\\fileserver\share\python.exe")).is_err());
        assert!(validate_safe_runtime_path(Path::new(r"C:\stems\..\evil\worker.py")).is_err());
        assert!(validate_safe_runtime_path(Path::new(r"C:\Twilight\stems\worker.py")).is_ok());
    }

    #[test]
    fn model_lock_verification_validates_streamed_sha256() {
        let dir = temp_dir("stem_lock");
        let weights = dir.join("htdemucs.th");
        fs::write(&weights, b"synthetic-model-weights-data").unwrap();
        let digest = stream_sha256_256kib(&weights).unwrap();

        let manifest = ModelLockManifest {
            version: 1,
            model_name: "htdemucs".into(),
            artifacts: vec![ModelLockArtifact {
                path: "htdemucs.th".into(),
                sha256: digest,
                size: Some(b"synthetic-model-weights-data".len() as u64),
            }],
            ..Default::default()
        };
        assert!(verify_model_lock_manifest(&manifest, &dir).is_ok());

        let bad_manifest = ModelLockManifest {
            artifacts: vec![ModelLockArtifact {
                path: "htdemucs.th".into(),
                sha256: "0000".into(),
                size: None,
            }],
            ..manifest
        };
        assert!(verify_model_lock_manifest(&bad_manifest, &dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn boundary_starts_and_remaining_ms_match_electron_contract() {
        assert_eq!(
            auto_mix_boundary_starts(180.0, AutoMixMode::SmartTransition, 0),
            vec![150.0]
        );
        assert_eq!(
            auto_mix_boundary_starts(180.0, AutoMixMode::SmartTransition, 1),
            vec![0.0]
        );
        let dj_out = auto_mix_boundary_starts(180.0, AutoMixMode::AiDJ, 0);
        assert_eq!(dj_out[0], 150.0);
        assert!(dj_out.contains(&80.0));
        let dj_in = auto_mix_boundary_starts(180.0, AutoMixMode::AiDJ, 1);
        assert_eq!(dj_in, vec![0.0, 25.0, 30.0]);

        let pb = PlaybackInfo {
            position: 175.0,
            duration: 185.0,
            upcoming_queue_index: 1,
            ..Default::default()
        };
        let sel = AutoMixSelection {
            current_start_seconds: 180.0,
            ..Default::default()
        };
        assert_eq!(auto_mix_remaining_ms(&pb, 8_000.0, Some(&sel)), Some(5_000.0));
        assert_eq!(auto_mix_remaining_ms(&pb, 2_000.0, Some(&sel)), None);
    }

    #[test]
    fn persistent_window_cache_enforces_bounds_and_partial_tail_matching() {
        let dir = temp_dir("window_cache");
        let path = dir.join("twilight-automix-windows.json");
        let src_id = "a".repeat(64);
        let params_sha = default_parameters_sha256();
        let mut cache = TwilightAutoMixWindowCache::with_path(&path, 128);

        let exact_id = TwilightAutoMixWindowIdentity {
            source_identity: src_id.clone(),
            source_start_seconds: 0.0,
            source_end_seconds: 60.0,
            model_version: TWILIGHT_AUTOMIX_MODEL_VERSION.into(),
            parameters_sha256: params_sha.clone(),
            window_start_seconds: 30.0,
            window_end_seconds: 60.0,
        };
        // Partial decoded tail 1ms short of 60.0
        let tail_feat = make_valid_window_features(&src_id, 30.0, 59.99, 60.0, false);
        cache.set(&exact_id, &tail_feat).unwrap();

        let reloaded = TwilightAutoMixWindowCache::with_path(&path, 128);
        let hit = reloaded.get(&exact_id).unwrap().expect("partial tail hit");
        assert!((hit.coverage.end_seconds - 59.99).abs() < 1e-6);

        // Verify 128-entry LRU eviction
        let mut bounded = TwilightAutoMixWindowCache::in_memory(128);
        for i in 0..135usize {
            let id_hex = format!("{i:064x}");
            let wid = TwilightAutoMixWindowIdentity {
                source_identity: id_hex.clone(),
                source_start_seconds: 0.0,
                source_end_seconds: 20.0,
                model_version: TWILIGHT_AUTOMIX_MODEL_VERSION.into(),
                parameters_sha256: params_sha.clone(),
                window_start_seconds: 0.0,
                window_end_seconds: 20.0,
            };
            let feat = make_valid_window_features(&id_hex, 0.0, 20.0, 20.0, true);
            bounded.set(&wid, &feat).unwrap();
        }
        assert_eq!(bounded.len(), 128);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stem_archive_path_validation_and_installer_verify_security_and_active_json() {
        assert!(validate_stem_archive_path("manifest.json").is_ok());
        assert!(validate_stem_archive_path("pack/runtime/python.exe").is_ok());
        assert!(validate_stem_archive_path("..\\evil.dll").is_err());
        assert!(validate_stem_archive_path("pack/CON.txt").is_err());
        assert!(validate_stem_archive_path("pack/LPT¹.txt").is_err());
        assert!(validate_stem_archive_path("pack/bad:stream").is_err());
        assert!(validate_stem_archive_path("pack/trailing ").is_err());

        let dir = temp_dir("stem_installer");
        let zip_path = dir.join("valid-pack.zip");
        let model_bytes = b"synthetic-checkpoint-bytes-for-test";
        let ckpt_sha = sha256_hex_bytes(model_bytes);
        let manifest_json = serde_json::to_vec(&json!({
            "modelVersion": STEM_MODEL_VERSION,
            "checkpointSha256": ckpt_sha,
            "python": "runtime/python.exe",
            "checkpoint": STEM_MODEL_REL_PATH,
        }))
        .unwrap();
        let lock_json = serde_json::to_vec(&json!({
            "modelVersion": STEM_MODEL_VERSION,
            "checkpointSha256": ckpt_sha,
        }))
        .unwrap();
        let python_bytes = b"MZ-synthetic-python";
        let inv_json = serde_json::to_vec(&json!({
            "files": {
                "manifest.json": { "bytes": manifest_json.len(), "sha256": sha256_hex_bytes(&manifest_json) },
                "model.lock.json": { "bytes": lock_json.len(), "sha256": sha256_hex_bytes(&lock_json) },
                "runtime/python.exe": { "bytes": python_bytes.len(), "sha256": sha256_hex_bytes(python_bytes) },
                "models/955717e8-8726e21a.th": { "bytes": model_bytes.len(), "sha256": ckpt_sha },
            }
        }))
        .unwrap();

        write_test_zip(
            &zip_path,
            &[
                ("pack/manifest.json", &manifest_json),
                ("pack/model.lock.json", &lock_json),
                ("pack/runtime/python.exe", python_bytes),
                ("pack/models/955717e8-8726e21a.th", model_bytes),
                ("pack/package-files.json", &inv_json),
            ],
        );

        let detector = Arc::new(AutoMixStemDetector::new(Some(dir.clone()), None));
        let installer = AutoMixStemInstaller::new(dir.clone(), None, Arc::clone(&detector));
        let cancel = AtomicBool::new(false);
        let status = installer.perform_install_sync(
            &zip_path,
            &cancel,
            Some(&ckpt_sha),
            Some(AutoMixStemPackCapability {
                directory: PathBuf::new(),
                cpu: true,
                gpu: false,
                gpu_name: None,
            }),
        );
        assert_eq!(status.phase, "ready", "unexpected status: {status:?}");
        let managed = managed_stem_pack_directories(&dir);
        assert_eq!(managed.len(), 1);
        assert!(managed[0].join("manifest.json").is_file());

        // Malicious ZIP rejected before extraction
        let bad_zip = dir.join("evil.zip");
        write_test_zip(&bad_zip, &[("pack/../evil.txt", b"x")]);
        let bad_status = installer.perform_install_sync(&bad_zip, &cancel, Some(&ckpt_sha), None);
        assert_eq!(bad_status.phase, "failed");
        assert_eq!(bad_status.reason.as_deref(), Some("invalid_archive"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stem_cache_trim_and_clear_enforce_budget() {
        let dir = temp_dir("stem_cache");
        fs::write(dir.join("aaa.npy"), vec![0u8; 4096]).unwrap();
        fs::write(dir.join("aaa.json"), b"{}").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(dir.join("bbb.npy"), vec![0u8; 4096]).unwrap();
        fs::write(dir.join("bbb.json"), b"{}").unwrap();
        fs::write(dir.join("orphan.tmp"), b"tmp").unwrap();

        let remaining = trim_stem_cache(&dir, 4500).unwrap();
        assert!(remaining <= 4500);
        assert!(!dir.join("orphan.tmp").exists());
        assert!(!dir.join("aaa.npy").exists());
        assert!(dir.join("bbb.npy").exists());

        clear_stem_cache(&dir).unwrap();
        assert_eq!(stem_cache_bytes(&dir), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tiny_and_truncated_zips_fail_cleanly_without_panicking_or_wedging_start_install() {
        let dir = temp_dir("tiny_zips");
        let detector = Arc::new(AutoMixStemDetector::new(Some(dir.clone()), None));
        let installer = Arc::new(AutoMixStemInstaller::new(
            dir.clone(),
            None,
            Arc::clone(&detector),
        ));
        let cancel = AtomicBool::new(false);

        for (name, bytes) in [
            ("empty.zip", &b""[..]),
            ("two_bytes.zip", &b"PK"[..]),
            ("ten_bytes_eocd.zip", &b"PK\x05\x06123456"[..]),
        ] {
            let p = dir.join(name);
            fs::write(&p, bytes).unwrap();
            let st = installer.perform_install_sync(&p, &cancel, None, None);
            assert_eq!(st.phase, "failed", "{name} should fail");
            assert_eq!(st.reason.as_deref(), Some("invalid_archive"), "{name}");
            assert!(!st.is_busy());
        }

        // start_install on 0-byte archive must transition to terminal failed without wedging future installs.
        let empty_zip = dir.join("empty_bg.zip");
        fs::write(&empty_zip, b"").unwrap();
        let _ = installer.start_install(empty_zip.clone(), None);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let st = installer.status();
            if !st.is_busy() {
                assert_eq!(st.phase, "failed");
                assert_eq!(st.reason.as_deref(), Some("invalid_archive"));
                break;
            }
            assert!(
                Instant::now() < deadline,
                "start_install wedged in {:?} on 0-byte ZIP",
                st.phase
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        // Subsequent start_install must not be wedged.
        let two_zip = dir.join("two_bg.zip");
        fs::write(&two_zip, b"PK").unwrap();
        let _ = installer.start_install(two_zip, None);
        let deadline2 = Instant::now() + Duration::from_secs(3);
        loop {
            let st = installer.status();
            if !st.is_busy() {
                assert_eq!(st.phase, "failed");
                assert_eq!(st.file_name.as_deref(), Some("two_bg.zip"));
                assert_eq!(st.reason.as_deref(), Some("invalid_archive"));
                break;
            }
            assert!(
                Instant::now() < deadline2,
                "subsequent start_install wedged in {:?}",
                st.phase
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip64_offset_size_overflow_returns_invalid_archive_without_panicking() {
        let dir = temp_dir("zip64_overflow");
        let zip_path = dir.join("overflow.zip");

        let mut data = Vec::new();
        // ZIP64 End of Central Directory Record at offset 0 (56 bytes)
        let mut z64_eocd = [0u8; 56];
        z64_eocd[0..4].copy_from_slice(b"PK\x06\x06");
        z64_eocd[4..12].copy_from_slice(&44u64.to_le_bytes());
        z64_eocd[32..40].copy_from_slice(&1u64.to_le_bytes()); // entry count
        z64_eocd[40..48].copy_from_slice(&(u64::MAX - 10).to_le_bytes()); // cd_size
        z64_eocd[48..56].copy_from_slice(&100u64.to_le_bytes()); // cd_offset -> overflows!
        data.extend_from_slice(&z64_eocd);

        // ZIP64 EOCD Locator (20 bytes) pointing to offset 0
        let mut loc = [0u8; 20];
        loc[0..4].copy_from_slice(b"PK\x06\x07");
        loc[8..16].copy_from_slice(&0u64.to_le_bytes());
        loc[16..20].copy_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&loc);

        // EOCD (22 bytes) with u16::MAX / u32::MAX triggers ZIP64 lookup
        let mut eocd = [0u8; 22];
        eocd[0..4].copy_from_slice(b"PK\x05\x06");
        eocd[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
        eocd[10..12].copy_from_slice(&u16::MAX.to_le_bytes());
        eocd[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        eocd[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        data.extend_from_slice(&eocd);

        fs::write(&zip_path, &data).unwrap();
        let detector = Arc::new(AutoMixStemDetector::new(Some(dir.clone()), None));
        let installer = AutoMixStemInstaller::new(dir.clone(), None, detector);
        let st = installer.perform_install_sync(&zip_path, &AtomicBool::new(false), None, None);
        assert_eq!(st.phase, "failed");
        assert_eq!(st.reason.as_deref(), Some("invalid_archive"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn model_lock_missing_model_version_returns_invalid_pack() {
        let dir = temp_dir("missing_model_version");
        let zip_path = dir.join("missing-mv.zip");
        let model_bytes = b"synthetic-checkpoint-bytes-for-test";
        let ckpt_sha = sha256_hex_bytes(model_bytes);
        let manifest_json = serde_json::to_vec(&json!({
            "modelVersion": STEM_MODEL_VERSION,
            "checkpointSha256": ckpt_sha,
            "python": "runtime/python.exe",
            "checkpoint": STEM_MODEL_REL_PATH,
        }))
        .unwrap();
        let lock_json = serde_json::to_vec(&json!({
            "checkpointSha256": ckpt_sha,
        }))
        .unwrap();
        write_test_zip(
            &zip_path,
            &[
                ("pack/manifest.json", &manifest_json),
                ("pack/model.lock.json", &lock_json),
                ("pack/runtime/python.exe", b"MZ-synthetic-python"),
                ("pack/models/955717e8-8726e21a.th", model_bytes),
            ],
        );

        let detector = Arc::new(AutoMixStemDetector::new(Some(dir.clone()), None));
        let installer = AutoMixStemInstaller::new(dir.clone(), None, detector);
        let st = installer.perform_install_sync(
            &zip_path,
            &AtomicBool::new(false),
            Some(&ckpt_sha),
            None,
        );
        assert_eq!(st.phase, "failed");
        assert_eq!(st.reason.as_deref(), Some("invalid_pack"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_key_matches_electron_json_stringify_sha256_parity() {
        let src_id = "a".repeat(64);
        let params_sha = default_parameters_sha256();
        let wid = TwilightAutoMixWindowIdentity {
            source_identity: src_id.clone(),
            source_start_seconds: 0.0,
            source_end_seconds: 180.0,
            model_version: TWILIGHT_AUTOMIX_MODEL_VERSION.into(),
            parameters_sha256: params_sha.clone(),
            window_start_seconds: 150.0,
            window_end_seconds: 180.0,
        };
        let key = twilight_automix_window_key(&wid).unwrap();
        // Matches Node `JSON.stringify([srcId, 0, 180, modelVersion, paramsSha, 150, 180])`.
        assert_eq!(
            key,
            "5c00d89f01447c9441b8947f60584c64d240676c0a413c40c8289e356c3e6ec0"
        );

        // Reloading an Electron-written cache file preserves integer-timestamp entries.
        let dir = temp_dir("electron_cache_parity");
        let path = dir.join("twilight-automix-windows.json");
        let feat = make_valid_window_features(&src_id, 150.0, 180.0, 180.0, true);
        let electron_json = json!({
            "version": 1,
            "entries": {
                key.clone(): {
                    "identity": {
                        "sourceIdentity": src_id,
                        "sourceStartSeconds": 0,
                        "sourceEndSeconds": 180,
                        "modelVersion": TWILIGHT_AUTOMIX_MODEL_VERSION,
                        "parametersSha256": params_sha,
                        "windowStartSeconds": 150,
                        "windowEndSeconds": 180,
                    },
                    "features": feat,
                    "writtenAt": 1700000000000u64,
                }
            }
        });
        fs::write(&path, serde_json::to_vec(&electron_json).unwrap()).unwrap();
        let loaded = TwilightAutoMixWindowCache::with_path(&path, 128);
        assert_eq!(loaded.len(), 1);
        assert!(loaded.get(&wid).unwrap().is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn oversize_window_cache_set_is_atomic_and_preserves_prior_entries() {
        let dir = temp_dir("window_cache_atomic");
        let path = dir.join("twilight-automix-windows.json");
        let params_sha = default_parameters_sha256();

        let ok_src = "1".repeat(64);
        let ok_wid = TwilightAutoMixWindowIdentity {
            source_identity: ok_src.clone(),
            source_start_seconds: 0.0,
            source_end_seconds: 20.0,
            model_version: TWILIGHT_AUTOMIX_MODEL_VERSION.into(),
            parameters_sha256: params_sha.clone(),
            window_start_seconds: 0.0,
            window_end_seconds: 20.0,
        };
        let ok_feat = make_valid_window_features(&ok_src, 0.0, 20.0, 20.0, true);

        let mut cache = TwilightAutoMixWindowCache::with_path(&path, 128);
        cache.set(&ok_wid, &ok_feat).unwrap();
        assert_eq!(cache.len(), 1);

        let big_src = "2".repeat(64);
        let big_wid = TwilightAutoMixWindowIdentity {
            source_identity: big_src.clone(),
            source_start_seconds: 0.0,
            source_end_seconds: 20.0,
            model_version: TWILIGHT_AUTOMIX_MODEL_VERSION.into(),
            parameters_sha256: params_sha,
            window_start_seconds: 0.0,
            window_end_seconds: 20.0,
        };
        let mut big_feat = make_valid_window_features(&big_src, 0.0, 20.0, 20.0, true);
        big_feat.frame_db = vec![-12.345_678_9; 2_000_000];

        let err = cache
            .set(&big_wid, &big_feat)
            .expect_err("oversize entry >16 MiB must fail");
        assert!(err.to_string().contains("budget"));
        assert_eq!(cache.len(), 1);
        assert!(cache.get(&ok_wid).unwrap().is_some());
        assert!(cache.get(&big_wid).unwrap().is_none());

        let reloaded = TwilightAutoMixWindowCache::with_path(&path, 128);
        assert_eq!(reloaded.len(), 1);
        assert!(reloaded.get(&ok_wid).unwrap().is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn group_follower_prepare_request_injects_stem_materials_and_rolls_back_all_or_none() {
        let mut leader_req = serde_json::Map::new();
        leader_req.insert("ruleVersion".into(), json!(TWILIGHT_AUTOMIX_RULE_VERSION));
        leader_req.insert("selectionId".into(), json!(101));
        leader_req.insert("materialDirectory".into(), json!("C:/leader/mat"));
        leader_req.insert(
            "stemMaterials".into(),
            json!({ "version": 2, "selectionId": 101 }),
        );

        let follower_mat = json!({
            "stemMaterials": { "version": 2, "selectionId": 202 }
        });
        let follower_req = build_follower_prepare_request(&leader_req, 202, Some(&follower_mat));
        assert_eq!(follower_req.get("selectionId"), Some(&json!(202)));
        assert!(!follower_req.contains_key("materialDirectory"));
        assert!(!follower_req.contains_key("stems"));
        assert_eq!(
            follower_req
                .get("stemMaterials")
                .and_then(|v| v.get("selectionId")),
            Some(&json!(202))
        );

        // When any follower fails stem preparation, leader and followers both drop stemMaterials.
        let mut rolled_back_leader = leader_req.clone();
        strip_stem_material_fields(&mut rolled_back_leader);
        assert!(!rolled_back_leader.contains_key("stemMaterials"));
        assert!(!rolled_back_leader.contains_key("stems"));

        let rolled_back_follower = build_follower_prepare_request(&rolled_back_leader, 202, None);
        assert_eq!(rolled_back_follower.get("selectionId"), Some(&json!(202)));
        assert!(!rolled_back_follower.contains_key("materialDirectory"));
        assert!(!rolled_back_follower.contains_key("stemMaterials"));
        assert!(!rolled_back_follower.contains_key("stems"));
    }
}
