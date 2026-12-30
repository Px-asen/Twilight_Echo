//! Per-plugin RPC concurrency coordinator (4 active / 32 queued), 3-failure exponential
//! circuit breaker, idempotency deduplication, late-response quarantine, and idle hibernation tracker.

use crate::error::{PluginError, Result};
use crate::proxy::is_loopback_host;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use super::manager::RpcPriority;
use futures::{FutureExt, future::{BoxFuture, WeakShared}};
use tokio::sync::Notify;
use tokio::time::Instant;
use url::Url;

pub const DEFAULT_MAX_CONCURRENT_RPC: usize = 4;
pub const DEFAULT_MAX_QUEUED_RPC: usize = 32;
pub const DEFAULT_CIRCUIT_FAILURE_THRESHOLD: u32 = 3;
pub const DEFAULT_CIRCUIT_BASE_COOLDOWN_MS: u64 = 15_000;
pub const DEFAULT_CIRCUIT_MAX_COOLDOWN_MS: u64 = 300_000;
pub const DEFAULT_IDEMPOTENCY_TTL_MS: u64 = 15_000;

pub const MIN_HOST_IDLE_HIBERNATE_MS: u64 = 60_000;
pub const MAX_HOST_IDLE_HIBERNATE_MS: u64 = 300_000;
pub const DEFAULT_HOST_IDLE_HIBERNATE_MS: u64 = 120_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCircuitSnapshot {
    pub consecutive_failures: u32,
    pub open: bool,
    pub open_remaining_ms: u64,
    pub in_flight: usize,
    pub queued: usize,
    pub late_quarantined_count: u64,
}

/// Optional work shares the plugin's slots and epoch, but cannot trip or reset
/// its main circuit. A plugin-wide outage still stops all three call paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum RpcCircuit {
    Plugin,
    Metadata,
    ImportPage,
    Movie,
}

#[derive(Debug, Default)]
struct Breaker {
    consecutive_failures: u32,
    open_until: Option<Instant>,
    first: Option<String>,
    last: String,
}

#[derive(Debug, Default)]
struct CircuitState {
    breakers: HashMap<RpcCircuit, Breaker>,
    queue: Vec<(RpcPriority, RpcCircuit, Arc<Notify>)>,
    in_flight: usize,
    idempotency: HashMap<String, (Instant, Value)>,
}

/// Queue ownership follows the caller, even when it is cancelled between wake and poll.
struct Slot<'a> {
    owner: &'a PluginRpcCoordinator,
    waiting: Option<Arc<Notify>>,
}

impl CircuitState {
    fn wake_next(&self, limit: usize) {
        if self.in_flight < limit && let Some((_, _, next)) = self.queue.first() {
            next.notify_one();
        }
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let mut st = self.owner.state.lock().unwrap();
        if let Some(ticket) = &self.waiting {
            st.queue.retain(|(_, _, n)| !Arc::ptr_eq(ticket, n));
        } else {
            st.in_flight -= 1;
        }
        st.wake_next(self.owner.max_concurrent);
    }
}

type ReadFuture = BoxFuture<'static, std::result::Result<Value, Arc<PluginError>>>;
type PendingReads = Vec<(std::sync::Weak<String>, WeakShared<ReadFuture>)>;

/// Coordinates per-plugin RPC calls with concurrency bounds, queueing cap,
/// exponential circuit-breaking, idempotency caching, and epoch quarantine on crash/hibernation.
#[derive(Clone)]
pub struct PluginRpcCoordinator {
    plugin_id: String,
    epoch: Arc<AtomicU64>,
    reads: Arc<std::sync::Mutex<PendingReads>>,
    max_concurrent: usize,
    max_queued: usize,
    failure_threshold: u32,
    base_cooldown: Duration,
    max_cooldown: Duration,
    idempotency_ttl: Duration,
    late_quarantined: Arc<AtomicU64>,
    state: Arc<std::sync::Mutex<CircuitState>>,
}

impl PluginRpcCoordinator {
    pub fn new(plugin_id: impl Into<String>) -> Self {
        Self::with_limits(
            plugin_id,
            DEFAULT_MAX_CONCURRENT_RPC,
            DEFAULT_MAX_QUEUED_RPC,
            DEFAULT_CIRCUIT_FAILURE_THRESHOLD,
            Duration::from_millis(DEFAULT_CIRCUIT_BASE_COOLDOWN_MS),
            Duration::from_millis(DEFAULT_CIRCUIT_MAX_COOLDOWN_MS),
            Duration::from_millis(DEFAULT_IDEMPOTENCY_TTL_MS),
        )
    }

    pub fn with_limits(
        plugin_id: impl Into<String>,
        max_concurrent: usize,
        max_queued: usize,
        failure_threshold: u32,
        base_cooldown: Duration,
        max_cooldown: Duration,
        idempotency_ttl: Duration,
    ) -> Self {
        let max_c = max_concurrent.max(1);
        Self {
            plugin_id: plugin_id.into(),
            epoch: Arc::new(AtomicU64::new(1)),
            reads: Default::default(),
            max_concurrent: max_c,
            max_queued,
            failure_threshold: failure_threshold.max(1),
            base_cooldown,
            max_cooldown,
            idempotency_ttl,
            late_quarantined: Arc::new(AtomicU64::new(0)),
            state: Arc::new(std::sync::Mutex::new(CircuitState::default())),
        }
    }

    /// Bumps the coordinator epoch, causing any already-started calls that finish later to be quarantined.
    pub async fn invalidate_epoch_and_reset(&self) -> u64 {
        let next = self.epoch.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut st) = self.state.lock() {
            st.idempotency.clear();
        }
        next
    }

    pub fn current_epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    pub async fn reset_circuit(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.breakers.clear();
        }
    }

    pub(super) fn import_queued(&self) -> bool {
        self.state.lock().unwrap().queue.iter().any(|(_, scope, _)| *scope == RpcCircuit::ImportPage)
    }

    pub async fn snapshot(&self) -> PluginCircuitSnapshot {
        let st = self.state.lock().expect("coordinator mutex poisoned");
        let now = Instant::now();
        let plugin = st.breakers.get(&RpcCircuit::Plugin);
        let rem = plugin
            .and_then(|b| b.open_until)
            .and_then(|until| until.checked_duration_since(now))
            .map_or(0, |d| d.as_millis() as u64);
        PluginCircuitSnapshot {
            consecutive_failures: plugin.map_or(0, |b| b.consecutive_failures),
            open: rem > 0,
            open_remaining_ms: rem,
            in_flight: st.in_flight,
            queued: st.queue.len(),
            late_quarantined_count: self.late_quarantined.load(Ordering::Relaxed),
        }
    }

    /// Executes `op` under concurrency limits, queue cap, idempotency deduplication, and circuit breaker.
    /// Uses RAII `Drop` guards for `queued` and `in_flight` so async cancellation never leaks slots.
    pub async fn execute<F, Fut>(&self, idempotency_key: Option<&str>, op: F) -> Result<Value>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Value>>,
    {
        self.execute_scoped(RpcCircuit::Plugin, idempotency_key, op).await
    }

    fn check_circuit(&self, st: &CircuitState, scope: RpcCircuit, now: Instant) -> Result<()> {
        let check = |circuit| {
            if let Some(until) = st.breakers.get(&circuit).and_then(|b| b.open_until)
                && until > now
            {
                let label = match circuit {
                    RpcCircuit::Plugin => "",
                    RpcCircuit::Metadata => "metadata ",
                    RpcCircuit::ImportPage => "playlist import ",
                    RpcCircuit::Movie => "MV ",
                };
                let breaker = &st.breakers[&circuit];
                return Err(PluginError::CircuitOpen(format!(
                    "plugin `{}` {label}circuit breaker open ({}ms remaining)\nfirst: {}\nlast: {}",
                    self.plugin_id, (until - now).as_millis().max(1),
                    breaker.first.as_deref().unwrap_or_default(), breaker.last
                )));
            }
            Ok(())
        };
        if scope != RpcCircuit::Plugin {
            check(RpcCircuit::Plugin)?;
        }
        check(scope)
    }

    pub(super) async fn execute_scoped<F, Fut>(
        &self,
        scope: RpcCircuit,
        idempotency_key: Option<&str>,
        op: F,
    ) -> Result<Value>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Value>>,
    {
        self.schedule(scope, idempotency_key, RpcPriority::Normal, op).await
    }

    /// No result cache or detached task: the last subscriber dropping cancels the bridge.
    pub(super) async fn share_read(
        &self,
        key: String,
        op: impl Future<Output = Result<Value>> + Send + 'static,
    ) -> Result<Value> {
        let shared = {
            let mut reads = self.reads.lock().unwrap();
            reads.retain(|(k, _)| k.strong_count() != 0);
            let pending = reads.iter().find_map(|(k, f)| {
                if *k.upgrade()? == key { f.upgrade() } else { None }
            });
            pending.unwrap_or_else(|| {
                let key = Arc::new(key);
                let weak = Arc::downgrade(&key);
                let f = async move {
                    let _key = key;
                    op.await.map_err(Arc::new)
                }.boxed().shared();
                reads.push((weak, f.downgrade().unwrap()));
                f
            })
        };
        shared.await.map_err(|err| Arc::try_unwrap(err).unwrap_or_else(|e| {
            use PluginError::*;
            match &*e {
                InvalidInput(s) => InvalidInput(s.clone()),
                PermissionDenied(s) => PermissionDenied(s.clone()),
                Security(s) => Security(s.clone()),
                NotFound(s) => NotFound(s.clone()),
                CircuitOpen(s) => CircuitOpen(s.clone()),
                Aborted(s) => Aborted(s.clone()),
                Timeout(s) => Timeout(s.clone()),
                Network(s) => Network(s.clone()),
                Runtime(s) => Runtime(s.clone()),
                _ => Other(e.to_string()),
            }
        }))
    }

    pub(super) async fn schedule<F, Fut>(
        &self,
        scope: RpcCircuit,
        idempotency_key: Option<&str>,
        priority: RpcPriority,
        op: F,
    ) -> Result<Value>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Value>>,
    {
        let start_epoch = self.current_epoch();
        let deadline = (scope == RpcCircuit::ImportPage).then(||
            Instant::now() + Duration::from_millis(super::manager::DEFAULT_RPC_TIMEOUT_MS)
        );
        let mut slot = {
            let mut st = self.state.lock().unwrap();
            let now = Instant::now();
            st.idempotency.retain(|_, (exp, _)| *exp > now);
            if let Some(key) = idempotency_key
                && let Some((_, cached)) = st.idempotency.get(key)
            {
                return Ok(cached.clone());
            }
            self.check_circuit(&st, scope, now)?;
            let waiting = if st.in_flight < self.max_concurrent && st.queue.is_empty() {
                st.in_flight += 1;
                None
            } else {
                if st.queue.len() >= self.max_queued {
                    return Err(PluginError::CircuitOpen(format!(
                        "plugin `{}` RPC queue full (max {})", self.plugin_id, self.max_queued
                    )));
                }
                let ticket = Arc::new(Notify::new());
                // Stable order within each priority.
                let pos = st.queue.partition_point(|(p, _, _)| *p <= priority);
                st.queue.insert(pos, (priority, scope, ticket.clone()));
                st.wake_next(self.max_concurrent);
                Some(ticket)
            };
            Slot { owner: self, waiting }
        };

        while let Some(ticket) = &slot.waiting {
            if let Some(end) = deadline {
                tokio::time::timeout_at(end, ticket.notified()).await
                    .map_err(|_| PluginError::Timeout("playlist import queue".into()))?;
            } else {
                ticket.notified().await;
            }
            let mut st = self.state.lock().unwrap();
            if self.current_epoch() != start_epoch {
                self.late_quarantined.fetch_add(1, Ordering::Relaxed);
                return Err(PluginError::Aborted("epoch changed while RPC queued".into()));
            }
            self.check_circuit(&st, scope, Instant::now())?;
            if st.in_flight < self.max_concurrent && Arc::ptr_eq(&st.queue[0].2, ticket) {
                st.queue.remove(0);
                st.in_flight += 1;
                slot.waiting = None;
                st.wake_next(self.max_concurrent);
            }
        }
        let outcome = if let Some(end) = deadline {
            tokio::time::timeout_at(end, op()).await
                .unwrap_or_else(|_| Err(PluginError::Timeout("playlist import page".into())))
        } else {
            op().await
        };
        let mut st = self.state.lock().unwrap();
        if self.current_epoch() != start_epoch {
            self.late_quarantined.fetch_add(1, Ordering::Relaxed);
            return Err(PluginError::Aborted(format!(
                "plugin `{}` epoch changed during RPC execution (late response quarantined)",
                self.plugin_id
            )));
        }

        match outcome {
            Ok(val) => {
                st.breakers.remove(&scope);
                if let Some(key) = idempotency_key {
                    st.idempotency.insert(
                        key.to_string(),
                        (Instant::now() + self.idempotency_ttl, val.clone()),
                    );
                }
                Ok(val)
            }
            Err(err) => {
                let trips_breaker = !matches!(
                    err,
                    PluginError::InvalidInput(_) | PluginError::PermissionDenied(_)
                    | PluginError::Aborted(_) | PluginError::CircuitOpen(_)
                );
                if trips_breaker {
                    let breaker = st.breakers.entry(scope).or_default();
                    breaker.last = crate::redact_sensitive_text(&err.to_string())
                        .lines().next().unwrap_or_default().chars().take(512).collect();
                    breaker.first.get_or_insert_with(|| breaker.last.clone());
                    breaker.consecutive_failures = breaker.consecutive_failures.saturating_add(1);
                    if breaker.consecutive_failures >= self.failure_threshold {
                        let shift = (breaker.consecutive_failures - self.failure_threshold).min(10);
                        let mult = 1u64.checked_shl(shift).unwrap_or(1024);
                        let delay_ms = (self.base_cooldown.as_millis() as u64)
                            .saturating_mul(mult)
                            .min(self.max_cooldown.as_millis() as u64);
                        breaker.open_until = Some(Instant::now() + Duration::from_millis(delay_ms));
                        if scope == RpcCircuit::ImportPage {
                            self.check_circuit(&st, scope, Instant::now())?;
                        }
                    }
                }
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rpc_coordinator_priority_shared_reads_and_cancellation() {
        let c = PluginRpcCoordinator::with_limits("p", 1, 2, 3, Duration::from_secs(1),
            Duration::from_secs(1), Duration::ZERO);
        let mut active = Box::pin(c.execute(None, std::future::pending));
        assert!(futures::poll!(&mut active).is_pending());
        let mut low = Box::pin(c.schedule(RpcCircuit::Metadata, None, RpcPriority::Low,
            || async { Ok(Value::Null) }));
        assert!(futures::poll!(&mut low).is_pending());
        let run = c.clone();
        let mut first = Box::pin(c.share_read("page".into(), async move {
            run.schedule(RpcCircuit::ImportPage, None, RpcPriority::High,
                || async { Ok(Value::Bool(true)) }).await
        }));
        let mut second = Box::pin(c.share_read("page".into(), async { panic!("duplicate page") }));
        assert!(futures::poll!(&mut first).is_pending());
        assert!(futures::poll!(&mut second).is_pending());
        assert!(c.import_queued());
        assert!(matches!(c.execute(None, std::future::pending).await, Err(PluginError::CircuitOpen(_))));
        drop(first);
        drop(active);
        assert!(futures::poll!(&mut low).is_pending());
        assert_eq!(second.await.unwrap(), true);
        low.await.unwrap();
        let run = c.clone();
        let mut flight = Box::pin(c.share_read("page".into(), async move {
            run.execute(None, std::future::pending).await
        }));
        let mut joined = Box::pin(c.share_read("page".into(), async { panic!("duplicate flight") }));
        assert!(futures::poll!(&mut flight).is_pending());
        assert!(futures::poll!(&mut joined).is_pending());
        drop(flight);
        assert_eq!(c.snapshot().await.in_flight, 1);
        drop(joined);
        assert_eq!(c.snapshot().await.in_flight, 0);
        assert_eq!(c.snapshot().await.queued, 0);
    }

    #[tokio::test]
    async fn rpc_coordinator_import_preserves_causes_and_ignores_cancellation() {
        let c = PluginRpcCoordinator::new("p");
        for _ in 0..3 {
            c.execute_scoped(RpcCircuit::Metadata, None, || async {
                Err(PluginError::Network("catalog".into()))
            }).await.unwrap_err();
            c.execute_scoped(RpcCircuit::ImportPage, None, || async {
                Err(PluginError::Aborted("cancel".into()))
            }).await.unwrap_err();
        }
        for cause in ["offline token=private", "timeout", "rate limited"] {
            let err = c.execute_scoped(RpcCircuit::ImportPage, None, || async {
                Err(PluginError::Network(cause.into()))
            }).await.unwrap_err();
            if cause == "rate limited" { assert!(matches!(err, PluginError::CircuitOpen(_))); }
            else { assert!(matches!(err, PluginError::Network(_))); }
        }
        let err = c.execute_scoped(RpcCircuit::ImportPage, None, std::future::pending).await.unwrap_err().to_string();
        assert!(err.contains("offline") && err.contains("rate limited") && !err.contains("private"));
        assert!(err.contains("ms remaining"));
        c.execute(None, || async { Ok(Value::Null) }).await.unwrap();
    }

    #[tokio::test]
    async fn rpc_coordinator_keeps_plugin_protection_across_optional_success_and_reset() {
        let coord = PluginRpcCoordinator::new("provider");
        let fail = || async { Err(PluginError::Timeout("slow".into())) };
        let ok = || async { Ok(Value::Null) };
        for _ in 0..3 {
            coord.execute_scoped(RpcCircuit::Movie, None, fail).await.unwrap_err();
            coord.execute(None, fail).await.unwrap_err();
            if !coord.snapshot().await.open {
                coord.execute_scoped(RpcCircuit::Metadata, None, ok).await.unwrap();
            }
        }
        assert_eq!(coord.snapshot().await.consecutive_failures, 3);
        assert!(matches!(
            coord.execute_scoped(RpcCircuit::Metadata, None, ok).await,
            Err(PluginError::CircuitOpen(_))
        ));
        coord.reset_circuit().await;
        coord.execute_scoped(RpcCircuit::Movie, None, ok).await.unwrap();
        coord.execute(None, ok).await.unwrap();
    }
}

/// Decides when a running JS plugin host is genuinely idle and safe to hibernate
/// (enforcing the 60s..=300s idle window and loopback playback URL keepalive guard).
#[derive(Debug, Clone)]
pub struct PluginHostIdleTracker {
    idle_timeout_ms: u64,
    last_activity_ms: u64,
    active_rpcs: HashMap<String, usize>,
    active_playback_url: Option<String>,
    pinned_plugins: HashSet<String>,
}

impl Default for PluginHostIdleTracker {
    fn default() -> Self {
        Self::new(DEFAULT_HOST_IDLE_HIBERNATE_MS, 0)
    }
}

impl PluginHostIdleTracker {
    pub fn new(requested_timeout_ms: u64, now_ms: u64) -> Self {
        let clamped =
            requested_timeout_ms.clamp(MIN_HOST_IDLE_HIBERNATE_MS, MAX_HOST_IDLE_HIBERNATE_MS);
        Self {
            idle_timeout_ms: clamped,
            last_activity_ms: now_ms,
            active_rpcs: HashMap::new(),
            active_playback_url: None,
            pinned_plugins: HashSet::new(),
        }
    }

    pub fn with_unclamped_timeout_for_test(timeout_ms: u64, now_ms: u64) -> Self {
        Self {
            idle_timeout_ms: timeout_ms,
            last_activity_ms: now_ms,
            active_rpcs: HashMap::new(),
            active_playback_url: None,
            pinned_plugins: HashSet::new(),
        }
    }

    pub fn idle_timeout_ms(&self) -> u64 {
        self.idle_timeout_ms
    }

    pub fn record_activity(&mut self, now_ms: u64) {
        self.last_activity_ms = self.last_activity_ms.max(now_ms);
    }

    pub fn begin_rpc(&mut self, plugin_id: &str, now_ms: u64) {
        self.record_activity(now_ms);
        *self.active_rpcs.entry(plugin_id.to_string()).or_insert(0) += 1;
    }

    pub fn end_rpc(&mut self, plugin_id: &str, now_ms: u64) {
        self.record_activity(now_ms);
        if let Some(cnt) = self.active_rpcs.get_mut(plugin_id) {
            *cnt = cnt.saturating_sub(1);
            if *cnt == 0 {
                self.active_rpcs.remove(plugin_id);
            }
        }
    }

    pub fn set_active_playback_url(&mut self, url: Option<String>, now_ms: u64) {
        self.record_activity(now_ms);
        self.active_playback_url = url.filter(|s| !s.trim().is_empty());
    }

    pub fn set_plugin_pinned(&mut self, plugin_id: &str, pinned: bool, now_ms: u64) {
        self.record_activity(now_ms);
        if pinned {
            self.pinned_plugins.insert(plugin_id.to_string());
        } else {
            self.pinned_plugins.remove(plugin_id);
        }
    }

    /// Returns `true` when active playback streams through a plugin-hosted loopback proxy (`127.0.0.1`, `localhost`, `::1`).
    pub fn has_loopback_playback_guard(&self) -> bool {
        let Some(raw) = self.active_playback_url.as_deref() else {
            return false;
        };
        Url::parse(raw)
            .ok()
            .and_then(|u| u.host_str().map(is_loopback_host))
            .unwrap_or(false)
    }

    /// Evaluates whether the plugin host can hibernate cleanly at `now_ms`.
    pub fn should_hibernate(&self, plugin_id: &str, now_ms: u64) -> bool {
        if self.pinned_plugins.contains(plugin_id) {
            return false;
        }
        if self.active_rpcs.get(plugin_id).copied().unwrap_or(0) > 0 {
            return false;
        }
        if self.has_loopback_playback_guard() {
            return false;
        }
        now_ms.saturating_sub(self.last_activity_ms) >= self.idle_timeout_ms
    }
}
