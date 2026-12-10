//! Privacy-preserving anonymous usage telemetry client (`telemetryClient.ts` & `shared/telemetry.ts` parity).
//!
//! Strictly gated on `AppSettings.telemetry_enabled`:
//! - Never records PII, track titles, artists, or local file paths.
//! - Only emits `app_start` and `session_summary` (`listeningSeconds`, `sessionSeconds`).
//! - Allows only `https:` or `http://localhost` / `http://127.0.0.1` endpoints.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};

pub const TELEMETRY_SCHEMA_VERSION: u32 = 1;
pub const TELEMETRY_ENDPOINT_ENV: &str = "TWILIGHT_TELEMETRY_ENDPOINT_URL";
pub const DEFAULT_TELEMETRY_ENDPOINT_URL: &str = "https://telemetry.aaapi.fun/v1/events";
pub const DEFAULT_FLUSH_INTERVAL: Duration = Duration::from_secs(30 * 60);
pub const DEFAULT_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(5 * 60);
pub const DEFAULT_MAX_QUEUED_EVENTS: usize = 120;
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_SEGMENT_SECONDS: f64 = (8 * 3600) as f64;
const MAX_INSTALL_ID_BYTES: usize = 4096;
const MAX_EVENT_QUEUE_BYTES: usize = 1024 * 1024;

pub type TelemetryTransport = Arc<
    dyn Fn(String, String, Duration) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>>
        + Send
        + Sync,
>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TelemetryEventType {
    #[serde(rename = "app_start")]
    AppStart,
    #[serde(rename = "session_summary")]
    SessionSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryEvent {
    pub schema_version: u32,
    pub install_id: String,
    pub session_id: String,
    pub timestamp: i64,
    pub app_version: String,
    pub platform: String,
    pub arch: String,
    #[serde(rename = "type")]
    pub event_type: TelemetryEventType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listening_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryBatchRequest {
    pub schema_version: u32,
    pub events: Vec<TelemetryEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallIdRecord {
    install_id: String,
}

pub fn is_telemetry_id(value: &str) -> bool {
    value.len() == 36
        && uuid::Uuid::parse_str(value).is_ok()
        && value.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

pub fn is_valid_telemetry_event(ev: &TelemetryEvent) -> bool {
    ev.schema_version == TELEMETRY_SCHEMA_VERSION
        && is_telemetry_id(&ev.install_id)
        && is_telemetry_id(&ev.session_id)
        && ev.timestamp >= 0
        && !ev.app_version.is_empty()
        && ev.app_version.len() <= 64
        && !ev.platform.is_empty()
        && ev.platform.len() <= 32
        && !ev.arch.is_empty()
        && ev.arch.len() <= 32
        && match ev.event_type {
            TelemetryEventType::AppStart => true,
            TelemetryEventType::SessionSummary => {
                ev.listening_seconds.is_some() && ev.session_seconds.is_some()
            }
        }
}

pub fn is_allowed_telemetry_endpoint(endpoint_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(endpoint_url.trim()) else {
        return false;
    };
    match parsed.scheme() {
        "https" => true,
        "http" => matches!(parsed.host_str(), Some("localhost" | "127.0.0.1")),
        _ => false,
    }
}

pub fn resolve_telemetry_endpoint_url() -> String {
    std::env::var(TELEMETRY_ENDPOINT_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_TELEMETRY_ENDPOINT_URL.to_string())
}

fn default_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[derive(Clone)]
pub struct TelemetryClientOptions {
    pub endpoint_url: String,
    pub state_dir: PathBuf,
    pub app_version: String,
    pub platform: String,
    pub arch: String,
    pub enabled: bool,
    pub max_queued_events: usize,
    pub request_timeout: Duration,
    pub transport: Option<TelemetryTransport>,
    pub now_ms: Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl TelemetryClientOptions {
    pub fn desktop_default(state_dir: PathBuf, enabled: bool, transport: Option<TelemetryTransport>) -> Self {
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "x86" => "ia32",
            "aarch64" => "arm64",
            other => other,
        };
        let platform = if cfg!(target_os = "windows") {
            "win32"
        } else {
            std::env::consts::OS
        };
        Self {
            endpoint_url: resolve_telemetry_endpoint_url(),
            state_dir,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            platform: platform.to_string(),
            arch: arch.to_string(),
            enabled,
            max_queued_events: DEFAULT_MAX_QUEUED_EVENTS,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            transport,
            now_ms: Arc::new(default_now_ms),
        }
    }
}

struct TelemetryInner {
    session_started_at: i64,
    queue: Vec<TelemetryEvent>,
    playing_since_ms: Option<i64>,
    listening_seconds: f64,
    reported_listening_seconds: u64,
    started: bool,
    session_ended: bool,
}

pub struct TelemetryClient {
    endpoint_url: String,
    state_dir: PathBuf,
    app_version: String,
    platform: String,
    arch: String,
    max_queued_events: usize,
    request_timeout: Duration,
    transport: Option<TelemetryTransport>,
    now_ms: Arc<dyn Fn() -> i64 + Send + Sync>,
    install_id: String,
    session_id: String,
    enabled: AtomicBool,
    flushing: AtomicBool,
    flush_requested_while_busy: AtomicBool,
    inner: Mutex<TelemetryInner>,
}

impl TelemetryClient {
    const INSTALL_ID_OPTS: JsonFileOptions<'static> = JsonFileOptions {
        label: "Telemetry install id",
        max_bytes: MAX_INSTALL_ID_BYTES,
    };
    const QUEUE_OPTS: JsonFileOptions<'static> = JsonFileOptions {
        label: "Telemetry event queue",
        max_bytes: MAX_EVENT_QUEUE_BYTES,
    };

    pub fn new(options: TelemetryClientOptions) -> Self {
        let install_id = Self::load_or_create_install_id(&options.state_dir);
        let session_id = uuid::Uuid::new_v4().to_string();
        let queue = Self::load_event_queue(&options.state_dir, &session_id, options.max_queued_events);
        let session_started_at = (options.now_ms)();
        Self {
            endpoint_url: options.endpoint_url.trim().to_string(),
            state_dir: options.state_dir,
            app_version: options.app_version,
            platform: options.platform,
            arch: options.arch,
            max_queued_events: options.max_queued_events.max(1),
            request_timeout: options.request_timeout,
            transport: options.transport,
            now_ms: options.now_ms,
            install_id,
            session_id,
            enabled: AtomicBool::new(options.enabled),
            flushing: AtomicBool::new(false),
            flush_requested_while_busy: AtomicBool::new(false),
            inner: Mutex::new(TelemetryInner {
                session_started_at,
                queue,
                playing_since_ms: None,
                listening_seconds: 0.0,
                reported_listening_seconds: 0,
                started: false,
                session_ended: false,
            }),
        }
    }

    pub fn install_id(&self) -> &str {
        &self.install_id
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub fn listening_seconds(&self) -> f64 {
        self.inner.lock().listening_seconds
    }

    pub fn queued_event_count(&self) -> usize {
        self.inner.lock().queue.len()
    }

    pub fn queued_events_snapshot(&self) -> Vec<TelemetryEvent> {
        self.inner.lock().queue.clone()
    }

    /// Runtime toggle for `AppSettings.telemetry_enabled`.
    /// Disabling immediately stops active segment tracking and suppresses all enqueues/flushes.
    /// Enabling starts the session if it has not yet started.
    pub fn set_enabled(&self, enabled: bool) {
        let prev = self.enabled.swap(enabled, Ordering::AcqRel);
        if !enabled {
            let mut inner = self.inner.lock();
            inner.playing_since_ms = None;
            return;
        }
        if !prev {
            self.start();
        }
    }

    /// Records `app_start` if telemetry is enabled and not yet started. Returns `true` if started.
    pub fn start(&self) -> bool {
        if !self.is_enabled() {
            return false;
        }
        let mut inner = self.inner.lock();
        if inner.started || inner.session_ended {
            return false;
        }
        inner.started = true;
        inner.session_started_at = (self.now_ms)();
        let ev = self.make_event(TelemetryEventType::AppStart, None, None);
        self.enqueue_locked(&mut inner, ev);
        true
    }

    /// Tracks playback state transitions. When disabled, closes any open segment without recording.
    pub fn observe_playback(&self, is_playing: bool) {
        let mut inner = self.inner.lock();
        if inner.session_ended {
            return;
        }
        if !self.is_enabled() {
            inner.playing_since_ms = None;
            return;
        }
        if is_playing {
            if inner.playing_since_ms.is_none() {
                inner.playing_since_ms = Some((self.now_ms)());
            }
        } else {
            self.close_playing_segment_locked(&mut inner);
        }
    }

    /// Periodic checkpoint: closes active segment and enqueues `session_summary` if listening time increased.
    /// Returns `true` if a new event was enqueued (caller may flush).
    pub fn checkpoint(&self) -> bool {
        if !self.is_enabled() {
            return false;
        }
        let mut inner = self.inner.lock();
        if inner.session_ended {
            return false;
        }
        self.close_playing_segment_locked(&mut inner);
        self.enqueue_listening_snapshot_locked(&mut inner)
    }

    /// Finalizes session and attempts to flush remaining events if telemetry is enabled.
    pub async fn end_session(&self) -> bool {
        if !self.is_enabled() {
            let mut inner = self.inner.lock();
            inner.playing_since_ms = None;
            inner.session_ended = true;
            return false;
        }
        {
            let mut inner = self.inner.lock();
            if inner.session_ended {
                return false;
            }
            inner.session_ended = true;
            self.close_playing_segment_locked(&mut inner);
            self.enqueue_listening_snapshot_locked(&mut inner);
        }
        self.flush().await
    }

    /// Flushes queued events to the configured HTTPS / localhost endpoint.
    pub async fn flush(&self) -> bool {
        if !self.is_enabled() {
            return false;
        }
        if self.flushing.swap(true, Ordering::AcqRel) {
            self.flush_requested_while_busy.store(true, Ordering::Release);
            return false;
        }

        let mut overall_ok = false;
        loop {
            self.flush_requested_while_busy.store(false, Ordering::Release);
            if !self.is_enabled()
                || self.endpoint_url.is_empty()
                || !is_allowed_telemetry_endpoint(&self.endpoint_url)
            {
                break;
            }
            let Some(ref transport) = self.transport else {
                break;
            };
            let batch = {
                let inner = self.inner.lock();
                if inner.queue.is_empty() {
                    break;
                }
                inner.queue.clone()
            };
            let payload = TelemetryBatchRequest {
                schema_version: TELEMETRY_SCHEMA_VERSION,
                events: batch.clone(),
            };
            let Ok(body) = serde_json::to_string(&payload) else {
                break;
            };
            match transport(self.endpoint_url.clone(), body, self.request_timeout).await {
                Ok(()) => {
                    let mut inner = self.inner.lock();
                    let drain_count = batch.len().min(inner.queue.len());
                    inner.queue.drain(..drain_count);
                    self.persist_queue_locked(&inner);
                    overall_ok = true;
                    if !self.flush_requested_while_busy.load(Ordering::Acquire)
                        || inner.queue.is_empty()
                    {
                        break;
                    }
                }
                Err(_) => {
                    break;
                }
            }
        }

        self.flushing.store(false, Ordering::Release);
        overall_ok
    }

    fn make_event(
        &self,
        event_type: TelemetryEventType,
        listening_seconds: Option<u64>,
        session_seconds: Option<u64>,
    ) -> TelemetryEvent {
        TelemetryEvent {
            schema_version: TELEMETRY_SCHEMA_VERSION,
            install_id: self.install_id.clone(),
            session_id: self.session_id.clone(),
            timestamp: (self.now_ms)(),
            app_version: self.app_version.clone(),
            platform: self.platform.clone(),
            arch: self.arch.clone(),
            event_type,
            listening_seconds,
            session_seconds,
        }
    }

    fn close_playing_segment_locked(&self, inner: &mut TelemetryInner) {
        let Some(since) = inner.playing_since_ms.take() else {
            return;
        };
        let elapsed_secs = ((self.now_ms)() - since) as f64 / 1000.0;
        if elapsed_secs.is_finite() && elapsed_secs > 0.0 {
            inner.listening_seconds += elapsed_secs.min(MAX_SEGMENT_SECONDS);
        }
    }

    fn enqueue_listening_snapshot_locked(&self, inner: &mut TelemetryInner) -> bool {
        let total_seconds = inner.listening_seconds.round().max(0.0) as u64;
        if total_seconds <= inner.reported_listening_seconds {
            return false;
        }
        let session_seconds = ((((self.now_ms)() - inner.session_started_at) as f64 / 1000.0)
            .round()
            .max(0.0)) as u64;
        let ev = self.make_event(
            TelemetryEventType::SessionSummary,
            Some(total_seconds),
            Some(session_seconds),
        );
        self.enqueue_locked(inner, ev);
        inner.reported_listening_seconds = total_seconds;
        true
    }

    fn enqueue_locked(&self, inner: &mut TelemetryInner, event: TelemetryEvent) {
        inner.queue.push(event);
        if inner.queue.len() > self.max_queued_events {
            let excess = inner.queue.len() - self.max_queued_events;
            inner.queue.drain(..excess);
        }
        self.persist_queue_locked(inner);
    }

    fn persist_queue_locked(&self, inner: &TelemetryInner) {
        let path = self.state_dir.join("event-queue.json");
        if let Err(err) =
            write_json_value_atomic(&path, &inner.queue, Self::QUEUE_OPTS, |q| {
                q.iter().all(is_valid_telemetry_event)
            })
        {
            tracing::warn!(%err, "telemetry event queue persistence failed");
        }
    }

    fn load_event_queue(
        state_dir: &Path,
        current_session_id: &str,
        max_queued: usize,
    ) -> Vec<TelemetryEvent> {
        let path = state_dir.join("event-queue.json");
        if let Ok(result) = load_json_file_with_backup::<Vec<TelemetryEvent>, _>(
            &path,
            Self::QUEUE_OPTS,
            |q| q.iter().all(is_valid_telemetry_event),
        ) {
            let loaded = match result {
                JsonFileLoadResult::Loaded(q) | JsonFileLoadResult::Recovered { value: q, .. } => q,
                JsonFileLoadResult::Missing => Vec::new(),
            };
            let mut filtered: Vec<TelemetryEvent> = loaded
                .into_iter()
                .filter(|ev| ev.session_id != current_session_id)
                .collect();
            if filtered.len() > max_queued {
                let excess = filtered.len() - max_queued;
                filtered.drain(..excess);
            }
            return filtered;
        }
        Vec::new()
    }

    fn load_or_create_install_id(state_dir: &Path) -> String {
        let path = state_dir.join("install-id.json");
        if let Ok(result) = load_json_file_with_backup::<InstallIdRecord, _>(
            &path,
            Self::INSTALL_ID_OPTS,
            |rec| is_telemetry_id(&rec.install_id),
        ) {
            match result {
                JsonFileLoadResult::Loaded(rec)
                | JsonFileLoadResult::Recovered { value: rec, .. } => return rec.install_id,
                JsonFileLoadResult::Missing => {}
            }
        }
        let install_id = uuid::Uuid::new_v4().to_string();
        let rec = InstallIdRecord {
            install_id: install_id.clone(),
        };
        if let Err(err) =
            write_json_value_atomic(&path, &rec, Self::INSTALL_ID_OPTS, |r| {
                is_telemetry_id(&r.install_id)
            })
        {
            tracing::warn!(%err, "telemetry install id persistence failed");
        }
        install_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicI64;

    #[test]
    fn endpoint_allowlist_enforces_https_or_loopback_http() {
        assert!(is_allowed_telemetry_endpoint("https://telemetry.aaapi.fun/v1/events"));
        assert!(is_allowed_telemetry_endpoint("http://localhost:8080/events"));
        assert!(is_allowed_telemetry_endpoint("http://127.0.0.1:9000/v1/events"));
        assert!(!is_allowed_telemetry_endpoint("http://telemetry.aaapi.fun/v1/events"));
        assert!(!is_allowed_telemetry_endpoint("ftp://localhost/events"));
        assert!(!is_allowed_telemetry_endpoint("not-a-url"));
    }

    #[test]
    fn disabled_telemetry_suppresses_start_and_playback_tracking() {
        let dir = tempfile::tempdir().expect("tempdir");
        let clock = Arc::new(AtomicI64::new(1_000_000));
        let clock_ref = clock.clone();
        let mut opts = TelemetryClientOptions::desktop_default(dir.path().to_path_buf(), false, None);
        opts.now_ms = Arc::new(move || clock_ref.load(Ordering::Relaxed));

        let client = TelemetryClient::new(opts);
        assert!(!client.start());
        assert_eq!(client.queued_event_count(), 0);
        client.observe_playback(true);
        clock.fetch_add(120_000, Ordering::Relaxed);
        client.observe_playback(false);
        assert!(!client.checkpoint());
        assert_eq!(client.queued_event_count(), 0);
        assert_eq!(client.listening_seconds(), 0.0);

        // Runtime opt-in starts session and tracks listening time with 8h sleep guard.
        client.set_enabled(true);
        assert_eq!(client.queued_event_count(), 1);
        client.observe_playback(true);
        clock.fetch_add(10 * 3600 * 1000, Ordering::Relaxed); // 10h jump clamped to 8h
        client.observe_playback(false);
        assert!((client.listening_seconds() - MAX_SEGMENT_SECONDS).abs() < 0.01);
        assert!(client.checkpoint());
        assert_eq!(client.queued_event_count(), 2);

        // Runtime opt-out suppresses further recording immediately.
        client.set_enabled(false);
        client.observe_playback(true);
        clock.fetch_add(60_000, Ordering::Relaxed);
        assert!(!client.checkpoint());
        assert_eq!(client.queued_event_count(), 2);
    }

    #[tokio::test]
    async fn flush_posts_json_batch_and_drains_queue_atomically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let received: Arc<Mutex<Vec<TelemetryBatchRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let recv_clone = received.clone();
        let transport: TelemetryTransport = Arc::new(move |url, body, _timeout| {
            let recv = recv_clone.clone();
            Box::pin(async move {
                assert_eq!(url, "https://telemetry.aaapi.fun/v1/events");
                let parsed: TelemetryBatchRequest =
                    serde_json::from_str(&body).map_err(|e| e.to_string())?;
                recv.lock().push(parsed);
                Ok(())
            })
        });

        let clock = Arc::new(AtomicI64::new(5_000_000));
        let clock_ref = clock.clone();
        let mut opts = TelemetryClientOptions::desktop_default(
            dir.path().to_path_buf(),
            true,
            Some(transport),
        );
        opts.now_ms = Arc::new(move || clock_ref.load(Ordering::Relaxed));

        let client = TelemetryClient::new(opts);
        let install_id = client.install_id().to_string();
        assert!(is_telemetry_id(&install_id));
        assert!(client.start());
        client.observe_playback(true);
        clock.fetch_add(45_000, Ordering::Relaxed);
        assert!(client.end_session().await);
        assert_eq!(client.queued_event_count(), 0);

        let batches = received.lock();
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].schema_version, TELEMETRY_SCHEMA_VERSION);
        assert_eq!(batches[0].events.len(), 2);
        assert_eq!(batches[0].events[0].event_type, TelemetryEventType::AppStart);
        assert_eq!(batches[0].events[1].event_type, TelemetryEventType::SessionSummary);
        assert_eq!(batches[0].events[1].listening_seconds, Some(45));

        // Second client instance reuses install-id.json.
        let opts2 = TelemetryClientOptions::desktop_default(dir.path().to_path_buf(), false, None);
        let client2 = TelemetryClient::new(opts2);
        assert_eq!(client2.install_id(), install_id);
    }
}
