//! Twilight AutoMix 6-step pipeline coordinator, window feature cache, and Demucs stem runtime.

use crate::analysis::{
    AnalysisOutput, AnalysisPoolConfig, AnalysisPriority, AnalysisTask, AudioAnalysisPool,
};
use crate::error::{TaeError, TaeResult};
use crate::ffi::{AutoMixCancel, Engine};
use crate::types::{
    AutoMixFeatures, AutoMixMode, AutoMixSelection, AutoMixSourceIdentity, PlaybackInfo, QueueItem,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Streaming buffer size (`256 KiB`) mandated for `model.lock.json` SHA-256 verification.
pub const STEM_HASH_BUFFER_BYTES: usize = 256 * 1024;
/// Default LRU capacity for [`AutoMixWindowCache`].
pub const AUTOMIX_WINDOW_CACHE_CAPACITY: usize = 256;

/// Entry stored in [`AutoMixWindowCache`].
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

/// Bounded LRU cache of pre-computed AutoMix transition window features.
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
    /// Creates an AutoMix window cache bounded to `capacity` tracks.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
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
        if !features.available {
            return;
        }
        let key = track_key.into();
        let entry = AutoMixWindowCacheEntry {
            track_key: key.clone(),
            features,
            updated_at_epoch_ms: 0,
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
            if entry.features.available {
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

/// Computes remaining seconds until track boundary trigger for proactive AutoMix preparation.
#[must_use]
pub fn auto_mix_boundary_starts(
    playback: &PlaybackInfo,
    lookahead_ms: f64,
    selection: Option<&AutoMixSelection>,
) -> Option<f64> {
    let duration_ms = playback.duration_ms();
    if duration_ms <= 0.0 || playback.upcoming_queue_index < 0 {
        return None;
    }
    let exit_ms = selection
        .filter(|s| s.current_exit_seconds > 0.0)
        .map_or(duration_ms, |s| s.current_exit_seconds * 1000.0);
    let remaining_ms = exit_ms - playback.position_ms();
    if remaining_ms >= 0.0 && remaining_ms <= lookahead_ms {
        Some(remaining_ms)
    } else {
        None
    }
}

/// Complete output of the 6-step AutoMix preparation pipeline.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoMixPipelineOutcome {
    pub current_identity: AutoMixSourceIdentity,
    pub next_identity: AutoMixSourceIdentity,
    pub current_features: AutoMixFeatures,
    pub next_features: AutoMixFeatures,
    pub selection: AutoMixSelection,
    pub bridge_bound: bool,
    pub bridge_response: Value,
}

/// Coordinates the 6-step Twilight AutoMix pipeline (`identify -> features -> select -> stems -> bind -> verify`).
pub struct TwilightAutoMixCoordinator {
    engine: Engine,
    pool: Arc<AudioAnalysisPool>,
    cache: Mutex<AutoMixWindowCache>,
    stem_service: Option<Arc<AutoMixStemService>>,
    active_cancel: Mutex<Option<Arc<AutoMixCancel>>>,
}

impl TwilightAutoMixCoordinator {
    /// Creates a coordinator with an owned analysis pool and optional stem separation service.
    #[must_use]
    pub fn new(
        engine: Engine,
        pool: Arc<AudioAnalysisPool>,
        stem_service: Option<Arc<AutoMixStemService>>,
    ) -> Self {
        Self {
            engine,
            pool,
            cache: Mutex::new(AutoMixWindowCache::default()),
            stem_service,
            active_cancel: Mutex::new(None),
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

    /// Cancels any in-flight AutoMix analysis pass.
    pub fn cancel_active(&self) {
        if let Some(tok) = self.active_cancel.lock().take() {
            tok.cancel();
        }
    }

    /// Executes the 6-step AutoMix pipeline between `current` and `next` queue items.
    pub fn prepare_transition(
        &self,
        mode: AutoMixMode,
        current: &QueueItem,
        next: &QueueItem,
        allow_stem_enhancement: bool,
    ) -> TaeResult<AutoMixPipelineOutcome> {
        if mode == AutoMixMode::Off {
            return Err(TaeError::InvalidArgument);
        }

        // Cancel any stale previous transition preparation.
        self.cancel_active();
        let cancel = Arc::new(AutoMixCancel::new(0)?);
        *self.active_cancel.lock() = Some(Arc::clone(&cancel));

        // Step 1: Identify both sources.
        let current_identity = self
            .engine
            .identify_automix_source(&current.source, Some(&cancel))?;
        let next_identity = self
            .engine
            .identify_automix_source(&next.source, Some(&cancel))?;

        let current_key = if current_identity.track_key.is_empty() {
            current.source.clone()
        } else {
            current_identity.track_key.clone()
        };
        let next_key = if next_identity.track_key.is_empty() {
            next.source.clone()
        } else {
            next_identity.track_key.clone()
        };

        // Step 2: Fetch or analyze AutoMix features under `BoundaryTransition` priority.
        let current_features =
            self.load_or_analyze_features(&current_key, &current.source, Arc::clone(&cancel))?;
        let next_features =
            self.load_or_analyze_features(&next_key, &next.source, Arc::clone(&cancel))?;

        // Step 3: Ask native engine to select transition curve & cue timing.
        let mode_str = match mode {
            AutoMixMode::Off => "off",
            AutoMixMode::SmartTransition => "smart-transition",
            AutoMixMode::AiDJ => "ai-dj",
        };
        let select_req = json!({
            "mode": mode_str,
            "current": {
                "id": current.id,
                "source": current.source,
                "features": current_features,
            },
            "next": {
                "id": next.id,
                "source": next.source,
                "features": next_features,
            },
            "allowStemEnhancement": allow_stem_enhancement,
        });
        let selection = self.engine.select_automix(&select_req)?;

        // Step 4: Optional Demucs stem worker enhancement when warranted & installed.
        let mut stems_payload = Value::Null;
        if allow_stem_enhancement
            && selection.use_stem_enhancement
            && self.stem_service.as_ref().is_some_and(|s| s.is_ready())
        {
            if let Some(stems) = &self.stem_service {
                let dur = selection.transition_duration_seconds.clamp(4.0, 24.0);
                let outro_start = (current_features.duration_seconds - dur).max(0.0);
                let job_id = format!(
                    "tae_stem_render_{}_{}",
                    std::process::id(),
                    Instant::now().elapsed().as_nanos()
                );
                let render_dir = std::env::temp_dir().join(job_id);
                if std::fs::create_dir_all(&render_dir).is_ok() {
                    let outro_wav = render_dir.join("outro.wav");
                    let intro_wav = render_dir.join("intro.wav");
                    let out_ok = Engine::render_pcm_segment_to_file(
                        &current.source,
                        &outro_wav,
                        outro_start,
                        outro_start + dur,
                        0.0,
                    );
                    let in_ok = Engine::render_pcm_segment_to_file(
                        &next.source,
                        &intro_wav,
                        selection.next_entry_seconds,
                        selection.next_entry_seconds + dur,
                        0.0,
                    );
                    if out_ok.is_ok() && in_ok.is_ok() {
                        if let Ok(enhanced) = stems.separate_pair(
                            &outro_wav.to_string_lossy(),
                            0.0,
                            &intro_wav.to_string_lossy(),
                            0.0,
                            dur,
                        ) {
                            stems_payload = enhanced;
                        }
                    }
                    let _ = std::fs::remove_dir_all(&render_dir);
                }
            }
        }

        // Step 5: Bind prepared plan onto native bridge.
        let bind_req = json!({
            "planId": selection.plan_id,
            "mode": mode_str,
            "currentSource": current.source,
            "nextSource": next.source,
            "selection": selection,
            "stems": stems_payload,
        });
        let bridge_response = self.engine.bind_bridge_automix_selection(&bind_req)?;
        let bridge_bound = bridge_response
            .get("bound")
            .and_then(Value::as_bool)
            .or_else(|| bridge_response.get("ok").and_then(Value::as_bool))
            .unwrap_or(true);

        // Step 6: Clear active cancel handle on completion.
        *self.active_cancel.lock() = None;

        Ok(AutoMixPipelineOutcome {
            current_identity,
            next_identity,
            current_features,
            next_features,
            selection,
            bridge_bound,
            bridge_response,
        })
    }

    fn load_or_analyze_features(
        &self,
        track_key: &str,
        source: &str,
        cancel: Arc<AutoMixCancel>,
    ) -> TaeResult<AutoMixFeatures> {
        if let Some(hit) = self.cache.lock().get(track_key).cloned() {
            return Ok(hit);
        }
        match self.pool.run_blocking(
            AnalysisPriority::BoundaryTransition,
            AnalysisTask::AutoMix {
                source: source.to_string(),
                options_json: None,
            },
            Some(cancel),
        )? {
            AnalysisOutput::AutoMix(res) => {
                self.cache
                    .lock()
                    .put(track_key.to_string(), res.features.clone());
                Ok(res.features)
            }
            _ => Err(TaeError::InternalError),
        }
    }
}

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
    pub artifacts: Vec<ModelLockArtifact>,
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
    let digest = hasher.finalize();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    Ok(out)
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
            let meta = std::fs::metadata(&full)?;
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

/// Probes whether the local AutoMix Python/Demucs stem runtime is safely installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoMixStemRuntimeStatus {
    pub ready: bool,
    pub python_path: Option<PathBuf>,
    pub worker_script: Option<PathBuf>,
    pub models_dir: Option<PathBuf>,
    pub reason: String,
}

/// Inspects stem worker prerequisites safely before invoking subprocesses.
pub struct AutoMixStemDetector;

impl AutoMixStemDetector {
    /// Checks Python executable, `worker.py`, and optional `model.lock.json` artifacts.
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
            let Ok(raw) = std::fs::read_to_string(lock_path) else {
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

/// Manages Python `worker.py` v2 `request.json -> result.json` stem separation requests.
pub struct AutoMixStemService {
    python_path: PathBuf,
    worker_script: PathBuf,
    models_dir: PathBuf,
    timeout: Duration,
    ready: bool,
}

impl AutoMixStemService {
    /// Constructs a stem worker service after path validation.
    pub fn new(
        python_path: PathBuf,
        worker_script: PathBuf,
        models_dir: PathBuf,
        lock_file: Option<&Path>,
        timeout: Duration,
    ) -> TaeResult<Self> {
        validate_safe_runtime_path(&python_path)?;
        validate_safe_runtime_path(&worker_script)?;
        validate_safe_runtime_path(&models_dir)?;
        let status = AutoMixStemDetector::inspect(
            Some(&python_path),
            Some(&worker_script),
            Some(&models_dir),
            lock_file,
        );
        Ok(Self {
            python_path,
            worker_script,
            models_dir,
            timeout,
            ready: status.ready,
        })
    }

    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Writes a v2 `request.json`, invokes `worker.py --request <req> --result <res>`,
    /// and returns parsed `result.json`.
    pub fn separate_pair(
        &self,
        current_source: &str,
        current_start_seconds: f64,
        next_source: &str,
        next_start_seconds: f64,
        duration_seconds: f64,
    ) -> TaeResult<Value> {
        if !self.ready {
            return Err(TaeError::BackendUnavailable);
        }
        let job_dir = std::env::temp_dir().join(format!(
            "tae_stem_job_{}_{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        std::fs::create_dir_all(&job_dir)?;
        struct DirCleanup(PathBuf);
        impl Drop for DirCleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = DirCleanup(job_dir.clone());

        let req_path = job_dir.join("request.json");
        let res_path = job_dir.join("result.json");
        let req_payload = json!({
            "schemaVersion": 2,
            "modelsDir": self.models_dir.to_string_lossy(),
            "durationSeconds": duration_seconds,
            "current": {
                "source": current_source,
                "startSeconds": current_start_seconds,
            },
            "next": {
                "source": next_source,
                "startSeconds": next_start_seconds,
            },
        });
        std::fs::write(&req_path, serde_json::to_vec(&req_payload)?)?;

        let mut cmd = Command::new(&self.python_path);
        cmd.arg(&self.worker_script)
            .arg("--request")
            .arg(&req_path)
            .arg("--result")
            .arg(&res_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn()?;
        let deadline = Instant::now() + self.timeout;
        loop {
            if let Some(status) = child.try_wait()? {
                let out = child.wait_with_output()?;
                if !status.success() {
                    return Err(TaeError::ProcessFailed {
                        binary: self.worker_script.display().to_string(),
                        status: status.code(),
                        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                    });
                }
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TaeError::ProcessFailed {
                    binary: self.worker_script.display().to_string(),
                    status: None,
                    stderr: "stem worker timed out".into(),
                });
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        let res_raw = std::fs::read_to_string(&res_path)?;
        Ok(serde_json::from_str(&res_raw)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn runtime_path_validator_rejects_unc_and_traversal() {
        assert!(validate_safe_runtime_path(Path::new(r"\\fileserver\share\python.exe")).is_err());
        assert!(validate_safe_runtime_path(Path::new(r"C:\stems\..\evil\worker.py")).is_err());
        assert!(validate_safe_runtime_path(Path::new(r"C:\Twilight\stems\worker.py")).is_ok());
    }

    #[test]
    fn model_lock_verification_validates_streamed_sha256() {
        let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tae_stem_lock_{}_{}", std::process::id(), id));
        std::fs::create_dir_all(&dir).unwrap();
        let weights = dir.join("htdemucs.th");
        std::fs::write(&weights, b"synthetic-model-weights-data").unwrap();
        let digest = stream_sha256_256kib(&weights).unwrap();

        let manifest = ModelLockManifest {
            version: 1,
            model_name: "htdemucs".into(),
            artifacts: vec![ModelLockArtifact {
                path: "htdemucs.th".into(),
                sha256: digest,
                size: Some(b"synthetic-model-weights-data".len() as u64),
            }],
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
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn automix_boundary_detection_respects_exit_seconds() {
        let pb = PlaybackInfo {
            position: 175.0,
            duration: 185.0,
            upcoming_queue_index: 1,
            ..Default::default()
        };
        let sel = AutoMixSelection {
            current_exit_seconds: 180.0,
            ..Default::default()
        };
        assert_eq!(
            auto_mix_boundary_starts(&pb, 8_000.0, Some(&sel)),
            Some(5_000.0)
        );
        assert_eq!(auto_mix_boundary_starts(&pb, 2_000.0, Some(&sel)), None);
    }
}
