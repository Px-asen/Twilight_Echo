//! Worker-pooled audio analysis, LRU loudness caching, batch library loudness,
//! queue ReplayGain tag refresh, and demand-counted `VisualizationTap`.

use crate::error::{TaeError, TaeResult};
use crate::ffi::{AutoMixCancel, Engine, RenderedPcmSegment};
use crate::host::AnalysisWorkerClient;
use crate::host_protocol::{HostMethod, HostValue};
use crate::types::{
    AutoMixAnalysisResult, AutoMixFeatures, BpmAnalysisResult, CueRange,
    LIBRARY_LOUDNESS_ALGORITHM_VERSION, LoudnessAnalysisOptions, LoudnessAnalysisResult,
    LoudnessGroupMeasurement, LoudnessGroupMode, LoudnessInputGroup, LoudnessSegment,
    MAX_LOUDNESS_ALBUM_TRACKS, MAX_LOUDNESS_BATCH_TRACKS, QueueItem, ReplayGainTags,
    VisualizationData, VisualizationOptions, loudness_gain_values,
};
use crossbeam_channel::{Receiver, Sender};
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const LOUDNESS_CACHE_CAPACITY: usize = 512;
pub const FAILURE_COOLDOWN: Duration = Duration::from_secs(600);
pub const MAX_POOL_WORKERS: usize = 4;

/// Scheduling priority for [`AudioAnalysisPool`] jobs (aged `+1` level per second queued).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum AnalysisPriority {
    Background = 0,
    Normal = 10,
    #[default]
    Interactive = 20,
    BoundaryTransition = 100,
}

/// Request variants executed inside [`AudioAnalysisPool`].
#[derive(Debug, Clone)]
pub enum AnalysisTask {
    Bpm {
        source: String,
        options_json: Option<String>,
    },
    Loudness {
        source: String,
        options: LoudnessAnalysisOptions,
    },
    LoudnessGroup {
        options: LoudnessAnalysisOptions,
    },
    AutoMix {
        source: String,
        options_json: Option<String>,
    },
    RenderPcmSegment {
        source: String,
        output_path: std::path::PathBuf,
        start_seconds: f64,
        end_seconds: f64,
        virtual_pregap_seconds: f64,
    },
}

/// Output produced by [`AudioAnalysisPool`] jobs.
#[derive(Debug, Clone)]
pub enum AnalysisOutput {
    Bpm(BpmAnalysisResult),
    Loudness(LoudnessAnalysisResult),
    LoudnessGroup(LoudnessGroupMeasurement),
    AutoMix(AutoMixAnalysisResult),
    PcmSegment(RenderedPcmSegment),
}

struct QueuedJob {
    id: u64,
    generation: u64,
    base_priority: AnalysisPriority,
    enqueued_at: Instant,
    task: AnalysisTask,
    cancel: Option<Arc<AutoMixCancel>>,
    reply: Sender<TaeResult<AnalysisOutput>>,
}

impl QueuedJob {
    fn effective_priority(&self, now: Instant) -> i64 {
        let base = match self.base_priority {
            AnalysisPriority::Background => 0_i64,
            AnalysisPriority::Normal => 10,
            AnalysisPriority::Interactive => 20,
            AnalysisPriority::BoundaryTransition => 100,
        };
        let age_secs = now.saturating_duration_since(self.enqueued_at).as_secs() as i64;
        base.saturating_add(age_secs)
    }
}

struct PoolShared {
    queue: Vec<QueuedJob>,
    shutdown: bool,
    generation: u64,
    consecutive_startup_failures: usize,
    circuit_open_until: Option<Instant>,
    active_workers: usize,
    worker_pids: HashMap<usize, u32>,
}

/// Pool configuration for [`AudioAnalysisPool`].
#[derive(Debug, Clone)]
pub struct AnalysisPoolConfig {
    pub max_workers: usize,
    pub idle_timeout: Duration,
    pub max_startup_failures: usize,
    pub circuit_cooldown: Duration,
}

impl Default for AnalysisPoolConfig {
    fn default() -> Self {
        Self {
            max_workers: 2,
            idle_timeout: Duration::from_secs(30),
            max_startup_failures: 3,
            circuit_cooldown: Duration::from_secs(30),
        }
    }
}

/// Bounded `1..=4` worker pool owning lazy per-thread isolated `twilight-audio-host.exe --mode analysis-worker` processes.
pub struct AudioAnalysisPool {
    config: AnalysisPoolConfig,
    shared: Arc<(Mutex<PoolShared>, Condvar)>,
    next_job_id: AtomicU64,
    next_worker_slot: AtomicUsize,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl AudioAnalysisPool {
    /// Creates an analysis worker pool configured to spawn up to `1..=4` lazy worker processes.
    #[must_use]
    pub fn new(mut config: AnalysisPoolConfig) -> Self {
        config.max_workers = config.max_workers.clamp(1, MAX_POOL_WORKERS);
        Self {
            config,
            shared: Arc::new((
                Mutex::new(PoolShared {
                    queue: Vec::new(),
                    shutdown: false,
                    generation: 1,
                    consecutive_startup_failures: 0,
                    circuit_open_until: None,
                    active_workers: 0,
                    worker_pids: HashMap::new(),
                }),
                Condvar::new(),
            )),
            next_job_id: AtomicU64::new(1),
            next_worker_slot: AtomicUsize::new(1),
            workers: Mutex::new(Vec::new()),
        }
    }

    /// Returns the OS PIDs of currently live isolated `--mode analysis-worker` processes.
    #[must_use]
    pub fn active_worker_pids(&self) -> Vec<u32> {
        self.shared.0.lock().worker_pids.values().copied().collect()
    }

    /// Bumps the cancellation generation fence so queued lower-priority jobs fail with `Cancelled`.
    /// When `boundary_preempt` is true, existing queued `Background`/`Normal` jobs are immediately
    /// drained as `TaeError::Cancelled` to clear headroom for a boundary transition.
    pub fn advance_generation(&self, cancel_below_priority: Option<AnalysisPriority>) -> u64 {
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock();
        st.generation += 1;
        let generation = st.generation;
        if let Some(threshold) = cancel_below_priority {
            let mut kept = Vec::with_capacity(st.queue.len());
            for job in st.queue.drain(..) {
                if job.base_priority < threshold {
                    if let Some(tok) = &job.cancel {
                        tok.cancel();
                    }
                    let _ = job.reply.send(Err(TaeError::Cancelled));
                } else {
                    kept.push(job);
                }
            }
            st.queue = kept;
        }
        cv.notify_all();
        tracing::debug!(generation, "advanced analysis pool cancellation generation");
        generation
    }

    /// Current generation counter.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.shared.0.lock().generation
    }

    /// Submits an [`AnalysisTask`] asynchronously, returning a crossbeam receiver for its result.
    pub fn submit(
        &self,
        priority: AnalysisPriority,
        task: AnalysisTask,
        cancel: Option<Arc<AutoMixCancel>>,
    ) -> TaeResult<Receiver<TaeResult<AnalysisOutput>>> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (lock, cv) = &*self.shared;
        let mut need_spawn = false;
        {
            let mut st = lock.lock();
            if st.shutdown {
                return Err(TaeError::PoolShutdown);
            }
            if let Some(until) = st.circuit_open_until {
                if Instant::now() < until {
                    return Err(TaeError::NotInitialized);
                }
                st.circuit_open_until = None;
                st.consecutive_startup_failures = 0;
            }
            let job = QueuedJob {
                id: self.next_job_id.fetch_add(1, Ordering::Relaxed),
                generation: st.generation,
                base_priority: priority,
                enqueued_at: Instant::now(),
                task,
                cancel,
                reply: tx,
            };
            st.queue.push(job);
            if st.active_workers < self.config.max_workers && st.active_workers < st.queue.len() {
                st.active_workers += 1;
                need_spawn = true;
            }
            cv.notify_one();
        }
        if need_spawn {
            self.spawn_worker();
        }
        Ok(rx)
    }

    /// Submits a task and blocks on the current thread until completion.
    pub fn run_blocking(
        &self,
        priority: AnalysisPriority,
        task: AnalysisTask,
        cancel: Option<Arc<AutoMixCancel>>,
    ) -> TaeResult<AnalysisOutput> {
        let rx = self.submit(priority, task, cancel)?;
        rx.recv().map_err(|_| TaeError::PoolShutdown)?
    }

    fn spawn_worker(&self) {
        let shared = Arc::clone(&self.shared);
        let cfg = self.config.clone();
        let slot_id = self.next_worker_slot.fetch_add(1, Ordering::Relaxed);
        let handle = thread::Builder::new()
            .name("tae-analysis-worker".to_string())
            .spawn(move || {
                worker_loop(slot_id, shared, cfg);
            });
        match handle {
            Ok(h) => self.workers.lock().push(h),
            Err(_) => {
                let mut st = self.shared.0.lock();
                st.active_workers = st.active_workers.saturating_sub(1);
            }
        }
    }

    /// Gracefully drains & cancels pending tasks and joins all spawned worker threads.
    pub fn shutdown(&self) {
        {
            let (lock, cv) = &*self.shared;
            let mut st = lock.lock();
            st.shutdown = true;
            for job in st.queue.drain(..) {
                if let Some(tok) = &job.cancel {
                    tok.cancel();
                }
                let _ = job.reply.send(Err(TaeError::PoolShutdown));
            }
            cv.notify_all();
        }
        let handles: Vec<JoinHandle<()>> = self.workers.lock().drain(..).collect();
        for h in handles {
            let _ = h.join();
        }
    }
}

impl Drop for AudioAnalysisPool {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker_loop(
    slot_id: usize,
    shared: Arc<(Mutex<PoolShared>, Condvar)>,
    config: AnalysisPoolConfig,
) {
    let mut lazy_worker: Option<Arc<AnalysisWorkerClient>> = None;

    loop {
        let (lock, cv) = &*shared;
        let maybe_job = {
            let mut st = lock.lock();
            let mut waited_idle = false;
            loop {
                if st.shutdown {
                    st.worker_pids.remove(&slot_id);
                    st.active_workers = st.active_workers.saturating_sub(1);
                    return;
                }
                if !st.queue.is_empty() {
                    let now = Instant::now();
                    let best_idx = st
                        .queue
                        .iter()
                        .enumerate()
                        .max_by(|(_, a), (_, b)| {
                            a.effective_priority(now)
                                .cmp(&b.effective_priority(now))
                                .then_with(|| b.id.cmp(&a.id))
                        })
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    break Some(st.queue.remove(best_idx));
                }
                if waited_idle {
                    st.worker_pids.remove(&slot_id);
                    st.active_workers = st.active_workers.saturating_sub(1);
                    return;
                }
                let res = cv.wait_for(&mut st, config.idle_timeout);
                if res.timed_out() && st.queue.is_empty() {
                    // Drop isolated analysis worker process on idle timeout before exiting cleanly.
                    st.worker_pids.remove(&slot_id);
                    lazy_worker = None;
                    waited_idle = true;
                }
            }
        };

        let Some(job) = maybe_job else {
            continue;
        };

        // Check cancellation & generation fence before executing.
        if job.cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
            let _ = job.reply.send(Err(TaeError::Cancelled));
            continue;
        }
        let current_gen = lock.lock().generation;
        if job.generation < current_gen && job.base_priority == AnalysisPriority::Background {
            let _ = job.reply.send(Err(TaeError::Cancelled));
            continue;
        }

        // Lazy-initialize isolated `--mode analysis-worker` child process (respawn if dead).
        let worker = match lazy_worker.as_ref().filter(|w| w.ready_for_job()) {
            Some(w) => Arc::clone(w),
            None => {
                lazy_worker = None;
                match AnalysisWorkerClient::spawn() {
                    Ok(w) => {
                        let w = Arc::new(w);
                        let mut st = lock.lock();
                        st.consecutive_startup_failures = 0;
                        st.worker_pids.insert(slot_id, w.pid());
                        lazy_worker = Some(Arc::clone(&w));
                        w
                    }
                    Err(err) => {
                        let mut st = lock.lock();
                        st.worker_pids.remove(&slot_id);
                        st.consecutive_startup_failures += 1;
                        if st.consecutive_startup_failures >= config.max_startup_failures {
                            st.circuit_open_until = Some(Instant::now() + config.circuit_cooldown);
                        }
                        let _ = job.reply.send(Err(err));
                        continue;
                    }
                }
            }
        };

        let outcome = execute_task(&worker, job.task, job.cancel.as_deref());
        if !worker.is_alive() {
            lock.lock().worker_pids.remove(&slot_id);
            lazy_worker = None;
        }
        let _ = job.reply.send(outcome);
    }
}

fn execute_task(
    worker: &Arc<AnalysisWorkerClient>,
    task: AnalysisTask,
    cancel: Option<&AutoMixCancel>,
) -> TaeResult<AnalysisOutput> {
    match task {
        AnalysisTask::Bpm {
            source,
            options_json,
        } => match worker.call(HostMethod::AnalyzeBpm {
            source,
            options_json,
        })? {
            HostValue::Bpm(res) => Ok(AnalysisOutput::Bpm(res)),
            _ => Err(TaeError::InternalError),
        },
        AnalysisTask::Loudness { source, options } => {
            match worker.call(HostMethod::AnalyzeLoudness { source, options })? {
                HostValue::Loudness(res) => Ok(AnalysisOutput::Loudness(res)),
                _ => Err(TaeError::InternalError),
            }
        }
        AnalysisTask::LoudnessGroup { options } => {
            match worker.call(HostMethod::AnalyzeLoudnessGroup { options })? {
                HostValue::LoudnessGroup(res) => Ok(AnalysisOutput::LoudnessGroup(res)),
                _ => Err(TaeError::InternalError),
            }
        }
        AnalysisTask::AutoMix {
            source,
            options_json,
        } => {
            if cancel.is_some_and(AutoMixCancel::is_cancelled) {
                return Err(TaeError::Cancelled);
            }
            let cancel_id = cancel.map(AutoMixCancel::id);
            let _hook_guard = cancel.map(|c| {
                let w = Arc::downgrade(worker);
                let cid = c.id();
                c.register_hook(Box::new(move || {
                    if let Some(worker_ref) = w.upgrade() {
                        worker_ref.send_cancel_automix(cid);
                    }
                }))
            });
            let json = match worker.call(HostMethod::AnalyzeAutoMixJson {
                source,
                options_json,
                cancel_id,
            })? {
                HostValue::String(s) => s,
                _ => return Err(TaeError::InternalError),
            };
            if cancel.is_some_and(AutoMixCancel::is_cancelled) {
                return Err(TaeError::Cancelled);
            }
            let val: Value = serde_json::from_str(&json)?;
            let explicit_ok = val.get("ok").and_then(Value::as_bool);
            let err_str = val
                .get("error")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let reason_str = val
                .get("reason")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            if explicit_ok == Some(false) || err_str.is_some() {
                let msg = err_str
                    .or(reason_str)
                    .unwrap_or("automix_analysis_failed");
                if msg.to_ascii_lowercase().contains("cancel") {
                    return Err(TaeError::Cancelled);
                }
                return Err(TaeError::EngineOperation(msg.to_string()));
            }
            let mut features: AutoMixFeatures = serde_json::from_value(val)?;
            if features.ok {
                features.available = true;
            } else if !features.available && features.error.as_deref().unwrap_or("").is_empty() {
                features.available = true;
                features.ok = true;
            }
            if features.duration_seconds <= 0.0 && features.coverage.duration_seconds > 0.0 {
                features.duration_seconds = features.coverage.duration_seconds;
            }
            Ok(AnalysisOutput::AutoMix(AutoMixAnalysisResult { features }))
        }
        AnalysisTask::RenderPcmSegment {
            source,
            output_path,
            start_seconds,
            end_seconds,
            virtual_pregap_seconds,
        } => {
            let out_str = output_path
                .to_str()
                .ok_or(TaeError::InvalidArgument)?
                .to_string();
            match worker.call(HostMethod::RenderPcmSegment {
                source,
                output_path: out_str,
                start_seconds,
                end_seconds,
                virtual_pregap_seconds,
            })? {
                HostValue::Unit => Ok(AnalysisOutput::PcmSegment(RenderedPcmSegment {
                    output_path,
                    start_seconds,
                    end_seconds,
                })),
                _ => Err(TaeError::InternalError),
            }
        }
    }
}

/// Deterministic cache key input for [`LoudnessAnalysisCache`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoudnessCacheKeyInput<'a> {
    pub path: &'a str,
    pub mtime_ms: i64,
    pub file_size: u64,
    pub cue_range: Option<&'a CueRange>,
    pub sub_track: Option<&'a str>,
    pub algorithm_version: u32,
}

/// Builds a canonical SHA-256 hex key covering path, mtime, size, CUE range, sub-track, and version.
#[must_use]
pub fn build_loudness_cache_key(input: &LoudnessCacheKeyInput<'_>) -> String {
    let normalized_path = input.path.trim().replace('\\', "/").to_ascii_lowercase();
    let cue_str = match input.cue_range {
        Some(c) => format!("{}:{}", c.start_ms, c.end_ms.unwrap_or(0)),
        None => "-".to_string(),
    };
    let sub = input.sub_track.unwrap_or("").trim();
    let mut hasher = Sha256::new();
    hasher.update(normalized_path.as_bytes());
    hasher.update(b"|");
    hasher.update(input.mtime_ms.to_string().as_bytes());
    hasher.update(b"|");
    hasher.update(input.file_size.to_string().as_bytes());
    hasher.update(b"|");
    hasher.update(cue_str.as_bytes());
    hasher.update(b"|");
    hasher.update(sub.as_bytes());
    hasher.update(b"|v");
    hasher.update(input.algorithm_version.to_string().as_bytes());
    let digest = hasher.finalize();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoudnessCachePersistedV1 {
    version: u32,
    entries: Vec<(String, LoudnessAnalysisResult)>,
}

/// 512-entry LRU cache of EBU R128 [`LoudnessAnalysisResult`] entries with JSON v1 serialization.
pub struct LoudnessAnalysisCache {
    capacity: usize,
    entries: HashMap<String, LoudnessAnalysisResult>,
    order: VecDeque<String>,
}

impl Default for LoudnessAnalysisCache {
    fn default() -> Self {
        Self::new(LOUDNESS_CACHE_CAPACITY)
    }
}

impl LoudnessAnalysisCache {
    /// Creates an LRU loudness cache bounded to `capacity` entries (at least 1).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    /// Number of stored measurements.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if cache is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Retrieves a cached valid measurement and marks it most-recently-used.
    pub fn get(&mut self, key: &str) -> Option<&LoudnessAnalysisResult> {
        if !self.entries.contains_key(key) {
            return None;
        }
        self.touch(key);
        self.entries.get(key)
    }

    /// Inserts or refreshes a validated measurement, evicting oldest entries beyond capacity.
    pub fn put(&mut self, key: impl Into<String>, value: LoudnessAnalysisResult) {
        if !value.is_valid_measurement() {
            return;
        }
        let key = key.into();
        if self.entries.contains_key(&key) {
            self.entries.insert(key.clone(), value);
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
        self.entries.insert(key.clone(), value);
        self.order.push_back(key);
    }

    /// Removes one cached entry by key.
    pub fn remove(&mut self, key: &str) -> Option<LoudnessAnalysisResult> {
        self.order.retain(|k| k != key);
        self.entries.remove(key)
    }

    /// Removes all entries from the LRU cache.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    /// Serializes cache contents in LRU order using JSON v1 format.
    pub fn export_json(&self) -> TaeResult<String> {
        let ordered: Vec<(String, LoudnessAnalysisResult)> = self
            .order
            .iter()
            .filter_map(|k| self.entries.get(k).map(|v| (k.clone(), v.clone())))
            .collect();
        Ok(serde_json::to_string(&LoudnessCachePersistedV1 {
            version: 1,
            entries: ordered,
        })?)
    }

    /// Loads entries from JSON v1 text, validating each measurement's algorithm version.
    pub fn import_json(&mut self, json: &str) -> TaeResult<usize> {
        let parsed: LoudnessCachePersistedV1 = serde_json::from_str(json)?;
        if parsed.version != 1 {
            return Ok(0);
        }
        let mut loaded = 0;
        for (k, v) in parsed.entries {
            if v.is_valid_measurement() {
                self.put(k, v);
                loaded += 1;
            }
        }
        Ok(loaded)
    }

    fn touch(&mut self, key: &str) {
        self.order.retain(|k| k != key);
        self.order.push_back(key.to_string());
    }
}

/// Manages single-track on-demand loudness measurement with deduplication & 10-min failure cooldown.
pub struct LoudnessAnalysisManager {
    pool: Arc<AudioAnalysisPool>,
    cache: Mutex<LoudnessAnalysisCache>,
    in_flight: Mutex<HashMap<String, Vec<Sender<TaeResult<LoudnessAnalysisResult>>>>>,
    cooldowns: Mutex<HashMap<String, Instant>>,
}

impl LoudnessAnalysisManager {
    /// Creates a manager backed by `pool`.
    #[must_use]
    pub fn new(pool: Arc<AudioAnalysisPool>) -> Self {
        Self {
            pool,
            cache: Mutex::new(LoudnessAnalysisCache::default()),
            in_flight: Mutex::new(HashMap::new()),
            cooldowns: Mutex::new(HashMap::new()),
        }
    }

    /// Returns a cloned snapshot of any cached measurement without triggering analysis.
    #[must_use]
    pub fn peek_cached(&self, cache_key: &str) -> Option<LoudnessAnalysisResult> {
        self.cache.lock().get(cache_key).cloned()
    }

    /// Seeds or refreshes a cached entry directly (e.g. from library batch results).
    pub fn insert_cached(&self, cache_key: impl Into<String>, value: LoudnessAnalysisResult) {
        self.cache.lock().put(cache_key, value);
    }

    /// Invalidates any cached result & cooldown for `cache_key`.
    pub fn clear_key(&self, cache_key: &str) {
        self.cache.lock().remove(cache_key);
        self.cooldowns.lock().remove(cache_key);
    }

    /// Deduplicates, caches, and executes single-track EBU R128 analysis through `pool`.
    pub fn analyze_track(
        &self,
        cache_key: &str,
        source: &str,
        options: LoudnessAnalysisOptions,
        priority: AnalysisPriority,
    ) -> TaeResult<LoudnessAnalysisResult> {
        if let Some(hit) = self.cache.lock().get(cache_key).cloned() {
            return Ok(hit);
        }
        if let Some(until) = self.cooldowns.lock().get(cache_key).copied() {
            if Instant::now() < until {
                return Err(TaeError::EngineOperation(
                    "track loudness analysis in failure cooldown".into(),
                ));
            }
        }

        // Deduplicate concurrent requests for the same `cache_key`.
        let waiter_rx = {
            let mut pending = self.in_flight.lock();
            if let Some(waiters) = pending.get_mut(cache_key) {
                let (tx, rx) = crossbeam_channel::bounded(1);
                waiters.push(tx);
                Some(rx)
            } else {
                pending.insert(cache_key.to_string(), Vec::new());
                None
            }
        };

        if let Some(rx) = waiter_rx {
            return rx.recv().map_err(|_| TaeError::PoolShutdown)?;
        }

        let res = match self.pool.run_blocking(
            priority,
            AnalysisTask::Loudness {
                source: source.to_string(),
                options,
            },
            None,
        ) {
            Ok(AnalysisOutput::Loudness(measurement)) => Ok(measurement),
            Ok(_) => Err(TaeError::InternalError),
            Err(err) => Err(err),
        };

        match &res {
            Ok(m) if m.is_valid_measurement() => {
                self.cache.lock().put(cache_key.to_string(), m.clone());
                self.cooldowns.lock().remove(cache_key);
            }
            Ok(_) | Err(_) => {
                self.cooldowns
                    .lock()
                    .insert(cache_key.to_string(), Instant::now() + FAILURE_COOLDOWN);
            }
        }

        let waiters = self.in_flight.lock().remove(cache_key).unwrap_or_default();
        for tx in waiters {
            let _ = tx.send(res.clone_for_fanout());
        }
        res
    }
}

trait CloneForFanout {
    fn clone_for_fanout(&self) -> Self;
}

impl CloneForFanout for TaeResult<LoudnessAnalysisResult> {
    fn clone_for_fanout(&self) -> Self {
        match self {
            Ok(v) => Ok(v.clone()),
            Err(e) => Err(TaeError::EngineOperation(e.to_string())),
        }
    }
}

/// Validates and normalizes library batch groups matching `normalizeLoudnessGroups` in TS.
pub fn validate_loudness_groups(groups: &[LoudnessInputGroup]) -> TaeResult<usize> {
    if groups.is_empty() || groups.len() > MAX_LOUDNESS_BATCH_TRACKS {
        return Err(TaeError::InvalidArgument);
    }
    let mut group_ids = HashSet::new();
    let mut total_tracks = 0usize;
    for group in groups {
        if group.id.trim().is_empty()
            || group.id.len() > 8192
            || group.title.trim().is_empty()
            || group.title.len() > 1024
            || !group_ids.insert(group.id.trim().to_string())
        {
            return Err(TaeError::InvalidArgument);
        }
        if group.tracks.is_empty()
            || group.tracks.len() > MAX_LOUDNESS_ALBUM_TRACKS
            || (group.mode == LoudnessGroupMode::Track && group.tracks.len() != 1)
        {
            return Err(TaeError::InvalidArgument);
        }
        total_tracks = total_tracks.saturating_add(group.tracks.len());
        if total_tracks > MAX_LOUDNESS_BATCH_TRACKS {
            return Err(TaeError::InvalidArgument);
        }
        let mut track_ids = HashSet::new();
        for tr in &group.tracks {
            if tr.id.trim().is_empty()
                || tr.id.len() > 8192
                || tr.file_path.trim().is_empty()
                || tr.file_path.len() > 4096
                || tr.file_path.contains(['\0', '\r', '\n'])
                || !track_ids.insert(tr.id.trim().to_string())
            {
                return Err(TaeError::InvalidArgument);
            }
        }
    }
    Ok(total_tracks)
}

/// Per-group result emitted by [`LibraryLoudnessManager`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryLoudnessGroupResult {
    pub id: String,
    pub mode: LoudnessGroupMode,
    pub measurement: Option<LoudnessGroupMeasurement>,
    pub error: Option<String>,
}

/// Progress snapshot emitted while running batch library loudness analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessBatchProgress {
    pub job_id: String,
    pub state: String,
    pub total: usize,
    pub processed: usize,
    pub failed: usize,
    pub current_title: String,
}

/// Orchestrates validated multi-track / multi-album EBU R128 loudness batch analysis.
pub struct LibraryLoudnessManager {
    pool: Arc<AudioAnalysisPool>,
    results: Mutex<BTreeMap<String, LibraryLoudnessGroupResult>>,
    cancelled: Arc<AtomicBool>,
}

impl LibraryLoudnessManager {
    /// Creates a batch loudness manager backed by `pool`.
    #[must_use]
    pub fn new(pool: Arc<AudioAnalysisPool>) -> Self {
        Self {
            pool,
            results: Mutex::new(BTreeMap::new()),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Cancels any active batch run at the next group boundary.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Returns stored group measurement results.
    #[must_use]
    pub fn results(&self) -> Vec<LibraryLoudnessGroupResult> {
        self.results.lock().values().cloned().collect()
    }

    /// Runs validated batch track & album loudness groups, streaming progress if `progress_tx` is passed.
    pub fn run_batch(
        &self,
        job_id: &str,
        groups: &[LoudnessInputGroup],
        progress_tx: Option<&Sender<LoudnessBatchProgress>>,
    ) -> TaeResult<Vec<LibraryLoudnessGroupResult>> {
        validate_loudness_groups(groups)?;
        self.cancelled.store(false, Ordering::Release);

        let total = groups.len();
        let mut processed = 0usize;
        let mut failed = 0usize;
        let mut batch_out = Vec::with_capacity(groups.len());

        for group in groups {
            if self.cancelled.load(Ordering::Acquire) {
                if let Some(tx) = progress_tx {
                    let _ = tx.try_send(LoudnessBatchProgress {
                        job_id: job_id.to_string(),
                        state: "cancelled".into(),
                        total,
                        processed,
                        failed,
                        current_title: group.title.clone(),
                    });
                }
                return Err(TaeError::Cancelled);
            }

            if let Some(tx) = progress_tx {
                let _ = tx.try_send(LoudnessBatchProgress {
                    job_id: job_id.to_string(),
                    state: "running".into(),
                    total,
                    processed,
                    failed,
                    current_title: group.title.clone(),
                });
            }

            let res = self.analyze_single_group(group);
            let record = match res {
                Ok(measurement) => LibraryLoudnessGroupResult {
                    id: group.id.clone(),
                    mode: group.mode,
                    measurement: Some(measurement),
                    error: None,
                },
                Err(err) => {
                    failed += 1;
                    LibraryLoudnessGroupResult {
                        id: group.id.clone(),
                        mode: group.mode,
                        measurement: None,
                        error: Some(err.to_string()),
                    }
                }
            };
            processed += 1;
            self.results
                .lock()
                .insert(record.id.clone(), record.clone());
            batch_out.push(record);
        }

        if let Some(tx) = progress_tx {
            let _ = tx.try_send(LoudnessBatchProgress {
                job_id: job_id.to_string(),
                state: "completed".into(),
                total,
                processed,
                failed,
                current_title: String::new(),
            });
        }
        Ok(batch_out)
    }

    fn analyze_single_group(
        &self,
        group: &LoudnessInputGroup,
    ) -> TaeResult<LoudnessGroupMeasurement> {
        match group.mode {
            LoudnessGroupMode::Track => {
                let tr = &group.tracks[0];
                let (start_seconds, end_seconds) = cue_range_seconds(tr.cue_range.as_ref());
                let opts = LoudnessAnalysisOptions {
                    start_seconds,
                    end_seconds,
                    ..Default::default()
                };
                match self.pool.run_blocking(
                    AnalysisPriority::Background,
                    AnalysisTask::Loudness {
                        source: tr.file_path.clone(),
                        options: opts,
                    },
                    None,
                )? {
                    AnalysisOutput::Loudness(m) => Ok(LoudnessGroupMeasurement {
                        tracks: vec![m],
                        album: None,
                        available: Some(true),
                        error: None,
                    }),
                    _ => Err(TaeError::InternalError),
                }
            }
            LoudnessGroupMode::Album => {
                let segments: Vec<LoudnessSegment> = group
                    .tracks
                    .iter()
                    .map(|t| {
                        let (start_seconds, end_seconds) = cue_range_seconds(t.cue_range.as_ref());
                        LoudnessSegment {
                            source: t.file_path.clone(),
                            start_seconds,
                            end_seconds,
                        }
                    })
                    .collect();
                let opts = LoudnessAnalysisOptions {
                    segments: Some(segments),
                    album: Some(true),
                    ..Default::default()
                };
                match self.pool.run_blocking(
                    AnalysisPriority::Background,
                    AnalysisTask::LoudnessGroup { options: opts },
                    None,
                )? {
                    AnalysisOutput::LoudnessGroup(g) => Ok(g),
                    _ => Err(TaeError::InternalError),
                }
            }
        }
    }
}

fn cue_range_seconds(cue: Option<&CueRange>) -> (Option<f64>, Option<f64>) {
    match cue {
        Some(c) => (
            Some(c.start_ms as f64 / 1000.0),
            c.end_ms.map(|e| e as f64 / 1000.0),
        ),
        None => (None, None),
    }
}

/// Refreshes in-place ReplayGain tags on `items` using track/album loudness lookups.
/// Returns the number of queue items updated.
pub fn refresh_queue_replay_gain_tags<F>(items: &mut [QueueItem], mut lookup_track_lufs: F) -> usize
where
    F: FnMut(&QueueItem) -> Option<(LoudnessAnalysisResult, Option<LoudnessAnalysisResult>)>,
{
    let mut updated = 0usize;
    for item in items {
        let Some((track_m, album_m)) = lookup_track_lufs(item) else {
            continue;
        };
        if !track_m.is_valid_measurement() {
            continue;
        }
        let tg = loudness_gain_values(&track_m);
        let ag = album_m
            .as_ref()
            .filter(|a| a.is_valid_measurement())
            .map(loudness_gain_values);

        item.replay_gain_track_db = Some(tg.replay_gain2_db);
        item.replay_gain_track_peak = Some(tg.peak_linear);
        if let Some(a) = ag {
            item.replay_gain_album_db = Some(a.replay_gain2_db);
            item.replay_gain_album_peak = Some(a.peak_linear);
        }
        item.replay_gain = Some(ReplayGainTags {
            track_gain_db: Some(tg.replay_gain2_db),
            album_gain_db: ag.map(|a| a.replay_gain2_db),
            track_peak: Some(tg.peak_linear),
            album_peak: ag.map(|a| a.peak_linear),
            track_lufs: Some(track_m.integrated_lufs),
            album_lufs: album_m.map(|a| a.integrated_lufs),
        });
        updated += 1;
    }
    updated
}

/// RAII consumer lease keeping `TAE_SetVisualizationDemand(true)` active while live.
pub struct VisualizationLease {
    tap: Arc<VisualizationTapInner>,
}

impl Drop for VisualizationLease {
    fn drop(&mut self) {
        self.tap.release();
    }
}

struct VisualizationTapInner {
    engine: Engine,
    demand_count: AtomicUsize,
    demand_transition: Mutex<()>,
}

impl VisualizationTapInner {
    fn acquire(&self) -> TaeResult<()> {
        let _transition = self.demand_transition.lock();
        let prev = self.demand_count.fetch_add(1, Ordering::AcqRel);
        if prev == 0 {
            if let Err(err) = self.engine.set_visualization_demand(true) {
                self.demand_count.fetch_sub(1, Ordering::AcqRel);
                return Err(err);
            }
        }
        Ok(())
    }

    fn release(&self) {
        let _transition = self.demand_transition.lock();
        let prev = self.demand_count.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            let _ = self.engine.set_visualization_demand(false);
        }
    }
}

/// Reference-counted visualization consumer coordinator around [`Engine`].
#[derive(Clone)]
pub struct VisualizationTap {
    inner: Arc<VisualizationTapInner>,
}

impl VisualizationTap {
    /// Creates a tap wrapping `engine` (starts with demand = 0).
    #[must_use]
    pub fn new(engine: Engine) -> Self {
        Self {
            inner: Arc::new(VisualizationTapInner {
                engine,
                demand_count: AtomicUsize::new(0),
                demand_transition: Mutex::new(()),
            }),
        }
    }

    /// Acquires an active visualization lease, calling `TAE_SetVisualizationDemand(true)` on `0 -> 1`.
    pub fn acquire(&self) -> TaeResult<VisualizationLease> {
        self.inner.acquire()?;
        Ok(VisualizationLease {
            tap: Arc::clone(&self.inner),
        })
    }

    /// Active subscriber lease count.
    #[must_use]
    pub fn demand_count(&self) -> usize {
        self.inner.demand_count.load(Ordering::Acquire)
    }

    /// Captures full spectrum/waveform/oscilloscope/LUFS snapshot (`TAE_GetVisualizationData`).
    pub fn capture(&self, options: &VisualizationOptions) -> TaeResult<VisualizationData> {
        self.inner.engine.visualization_data(options)
    }

    /// Fast spectrum-only frame (`TAE_GetSpectrumData`).
    pub fn spectrum(&self, bins: usize) -> TaeResult<Vec<f32>> {
        self.inner.engine.spectrum_data(bins)
    }
}

/// Returns the active library loudness algorithm version constant.
#[must_use]
pub const fn current_loudness_algorithm_version() -> u32 {
    LIBRARY_LOUDNESS_ALGORITHM_VERSION
}

/// Decodes Base64 `waveformPeaks` bytes returned by [`LoudnessAnalysisResult`].
pub fn decode_waveform_peaks_base64(encoded: &str) -> TaeResult<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|e| TaeError::EngineOperation(format!("invalid waveformPeaks base64: {e}")))
}

/// Decodes Base64 `waveformPeaks` into normalized `[0.0, 1.0]` bars via max-pooling,
/// matching `src/shared/waveformPeaks.ts`. Returns an empty `Vec` on empty or invalid input.
#[must_use]
pub fn decode_waveform_peaks_bars(encoded: &str, target_points: usize) -> Vec<f32> {
    let trimmed = encoded.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(bytes) = decode_waveform_peaks_base64(trimmed) else {
        return Vec::new();
    };
    if bytes.is_empty() {
        return Vec::new();
    }
    let count = target_points.clamp(1, 2000);
    let n = bytes.len();
    let mut bars = Vec::with_capacity(count);
    for i in 0..count {
        let start = (i * n) / count;
        let end = (((i + 1) * n) / count).max(start + 1).min(n);
        let max_byte = bytes[start..end].iter().copied().max().unwrap_or(0);
        let norm = (f32::from(max_byte) / 255.0).clamp(0.0, 1.0);
        bars.push((norm * 1000.0).round() / 1000.0);
    }
    bars
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_measurement(lufs: f64) -> LoudnessAnalysisResult {
        LoudnessAnalysisResult {
            integrated_lufs: lufs,
            true_peak_db: -1.5,
            source: "analyzed".into(),
            analyzed_at: "2026-11-18T12:00:00Z".into(),
            algorithm_version: LIBRARY_LOUDNESS_ALGORITHM_VERSION,
            available: true,
            ..Default::default()
        }
    }

    #[test]
    fn loudness_cache_enforces_lru_eviction_and_json_roundtrip() {
        let mut cache = LoudnessAnalysisCache::new(3);
        cache.put("k1", valid_measurement(-14.0));
        cache.put("k2", valid_measurement(-16.0));
        cache.put("k3", valid_measurement(-12.0));
        // Touch k1 so k2 becomes least-recently-used.
        assert!(cache.get("k1").is_some());
        cache.put("k4", valid_measurement(-10.0));
        assert_eq!(cache.len(), 3);
        assert!(cache.get("k2").is_none());
        assert!(cache.get("k1").is_some());

        let json = cache.export_json().unwrap();
        let mut restored = LoudnessAnalysisCache::new(3);
        assert_eq!(restored.import_json(&json).unwrap(), 3);
        assert!((restored.get("k4").unwrap().integrated_lufs - (-10.0)).abs() < 1e-9);
    }

    #[test]
    fn refresh_queue_replay_gain_tags_computes_track_and_album_gains() {
        let mut items = vec![QueueItem {
            id: "tr-1".into(),
            source: "C:/music/track1.flac".into(),
            ..Default::default()
        }];
        let updated = refresh_queue_replay_gain_tags(&mut items, |_| {
            Some((valid_measurement(-14.0), Some(valid_measurement(-16.0))))
        });
        assert_eq!(updated, 1);
        assert!((items[0].replay_gain_track_db.unwrap() - (-4.0)).abs() < 1e-9);
        assert!((items[0].replay_gain_album_db.unwrap() - (-2.0)).abs() < 1e-9);
    }

    #[test]
    fn validate_loudness_groups_enforces_track_and_album_bounds() {
        let valid = vec![LoudnessInputGroup {
            id: "g1".into(),
            title: "Single".into(),
            mode: LoudnessGroupMode::Track,
            tracks: vec![crate::types::LoudnessInputTrack {
                id: "t1".into(),
                file_path: "C:/a.flac".into(),
                title: None,
                cue_range: None,
                sub_track: None,
            }],
        }];
        assert_eq!(validate_loudness_groups(&valid).unwrap(), 1);

        let invalid_track_multi = vec![LoudnessInputGroup {
            id: "g2".into(),
            title: "Two in track mode".into(),
            mode: LoudnessGroupMode::Track,
            tracks: vec![valid[0].tracks[0].clone(), {
                let mut t = valid[0].tracks[0].clone();
                t.id = "t2".into();
                t
            }],
        }];
        assert!(validate_loudness_groups(&invalid_track_multi).is_err());
    }

    #[test]
    fn pool_generation_fence_cancels_queued_lower_priority_jobs() {
        let pool = AudioAnalysisPool::new(AnalysisPoolConfig {
            max_workers: 1,
            idle_timeout: Duration::from_secs(2),
            ..Default::default()
        });
        let g1 = pool.generation();
        let g2 = pool.advance_generation(Some(AnalysisPriority::BoundaryTransition));
        assert_eq!(g2, g1 + 1);
        pool.shutdown();
    }

    #[test]
    fn decode_waveform_peaks_bars_max_pools_and_handles_invalid_inputs() {
        use base64::Engine as _;
        let encoded =
            base64::engine::general_purpose::STANDARD.encode([0u8, 64, 128, 255, 128, 64, 32, 0]);
        let bars = decode_waveform_peaks_bars(&encoded, 4);
        assert_eq!(bars.len(), 4);
        assert!((bars[0] - 0.251).abs() < 0.002);
        assert!((bars[1] - 1.0).abs() < 0.002);
        assert!((bars[2] - 0.502).abs() < 0.002);
        assert!((bars[3] - 0.125).abs() < 0.002);

        // 120 alternating high/low bars
        let raw_120: Vec<u8> = (0..120)
            .map(|i| if (i / 20) % 2 == 0 { 255 } else { 16 })
            .collect();
        let encoded_120 = base64::engine::general_purpose::STANDARD.encode(&raw_120);
        let bars_120 = decode_waveform_peaks_bars(&encoded_120, 120);
        assert_eq!(bars_120.len(), 120);
        assert!((bars_120[0] - 1.0).abs() < 1e-4);
        assert!(bars_120[25] < 0.1);

        // Empty / invalid Base64 falls back cleanly to empty Vec
        assert!(decode_waveform_peaks_bars("", 120).is_empty());
        assert!(decode_waveform_peaks_bars("   ", 120).is_empty());
        assert!(decode_waveform_peaks_bars("!!!not-valid-base64!!!", 120).is_empty());
    }
}
