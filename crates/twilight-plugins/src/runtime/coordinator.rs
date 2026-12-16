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
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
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
    Movie,
}

#[derive(Debug, Default)]
struct Breaker {
    consecutive_failures: u32,
    open_until: Option<Instant>,
}

#[derive(Debug, Default)]
struct CircuitState {
    breakers: HashMap<RpcCircuit, Breaker>,
    queued: usize,
    in_flight: usize,
    idempotency: HashMap<String, (Instant, Value)>,
}

struct QueuedCounterGuard {
    state: Arc<std::sync::Mutex<CircuitState>>,
    armed: bool,
}

impl Drop for QueuedCounterGuard {
    fn drop(&mut self) {
        if self.armed
            && let Ok(mut st) = self.state.lock()
        {
            st.queued = st.queued.saturating_sub(1);
        }
    }
}

struct InFlightCounterGuard {
    state: Arc<std::sync::Mutex<CircuitState>>,
    armed: bool,
}

impl Drop for InFlightCounterGuard {
    fn drop(&mut self) {
        if self.armed
            && let Ok(mut st) = self.state.lock()
        {
            st.in_flight = st.in_flight.saturating_sub(1);
        }
    }
}

/// Coordinates per-plugin RPC calls with concurrency bounds, queueing cap,
/// exponential circuit-breaking, idempotency caching, and epoch quarantine on crash/hibernation.
#[derive(Clone)]
pub struct PluginRpcCoordinator {
    plugin_id: String,
    epoch: Arc<AtomicU64>,
    semaphore: Arc<Semaphore>,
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
            semaphore: Arc::new(Semaphore::new(max_c)),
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
            queued: st.queued,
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
                    RpcCircuit::Movie => "MV ",
                };
                return Err(PluginError::CircuitOpen(format!(
                    "plugin `{}` {label}circuit breaker open ({}ms remaining)",
                    self.plugin_id, (until - now).as_millis()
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
        let start_epoch = self.current_epoch();
        let now = Instant::now();

        let mut queued_guard = QueuedCounterGuard {
            state: self.state.clone(),
            armed: false,
        };

        {
            let mut st = self.state.lock().expect("coordinator mutex poisoned");
            st.idempotency.retain(|_, (exp, _)| *exp > now);

            if let Some(key) = idempotency_key
                && let Some((_, cached)) = st.idempotency.get(key)
            {
                return Ok(cached.clone());
            }

            self.check_circuit(&st, scope, now)?;

            if st.in_flight >= self.max_concurrent {
                if st.queued >= self.max_queued {
                    return Err(PluginError::CircuitOpen(format!(
                        "plugin `{}` RPC queue full (max {})",
                        self.plugin_id, self.max_queued
                    )));
                }
                st.queued += 1;
                queued_guard.armed = true;
            }
        }

        let permit_res: std::result::Result<OwnedSemaphorePermit, _> =
            self.semaphore.clone().acquire_owned().await;
        let _permit = match permit_res {
            Ok(p) => p,
            Err(_) => {
                drop(queued_guard);
                return Err(PluginError::Runtime("RPC semaphore closed".into()));
            }
        };

        let mut in_flight_guard = InFlightCounterGuard {
            state: self.state.clone(),
            armed: false,
        };

        {
            let mut st = self.state.lock().expect("coordinator mutex poisoned");
            if queued_guard.armed {
                st.queued = st.queued.saturating_sub(1);
                queued_guard.armed = false;
            }
            if self.current_epoch() != start_epoch {
                self.late_quarantined.fetch_add(1, Ordering::Relaxed);
                return Err(PluginError::Aborted(format!(
                    "plugin `{}` epoch changed while RPC queued (late response quarantined)",
                    self.plugin_id
                )));
            }
            // The circuit can open while this call is waiting for a slot.
            self.check_circuit(&st, scope, Instant::now())?;
            st.in_flight += 1;
            in_flight_guard.armed = true;
        }

        let outcome = op().await;

        let mut st = self.state.lock().expect("coordinator mutex poisoned");
        if in_flight_guard.armed {
            st.in_flight = st.in_flight.saturating_sub(1);
            in_flight_guard.armed = false;
        }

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
                );
                if trips_breaker {
                    let breaker = st.breakers.entry(scope).or_default();
                    breaker.consecutive_failures = breaker.consecutive_failures.saturating_add(1);
                    if breaker.consecutive_failures >= self.failure_threshold {
                        let shift = (breaker.consecutive_failures - self.failure_threshold).min(10);
                        let mult = 1u64.checked_shl(shift).unwrap_or(1024);
                        let delay_ms = (self.base_cooldown.as_millis() as u64)
                            .saturating_mul(mult)
                            .min(self.max_cooldown.as_millis() as u64);
                        breaker.open_until = Some(Instant::now() + Duration::from_millis(delay_ms));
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
