//! Unified thread-safe [`TwilightRuntime`] hub integrating [`AppCore`]
//! (`twilight-db`, `twilight-media`, `twilight-theme`, `tae`) with:
//! - `twilight-network` (`NetworkSourcesManager`, `RadioService`, `RadioBrowserClient`,
//!   `PodcastService`, custom `tae::InputProvider` / `tae::SeekableInputStream`)
//! - `twilight-plugins` (`PluginManager`, `PureRustNcmGateway`, `CoreNcmListeningSync`,
//!   `NcmSongCache`, `CoreNcmCloudTransferService`, `HostServices`, `DeclarativeExperienceHost`)
//! - `twilight-bridge` (`BridgeSender`, `GroupCatalog`, `SyncGroupEngine`, `DlnaClient`,
//!   `ChromecastClient`, `RemoteHttpServer`)

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex as SyncMutex, RwLock as SyncRwLock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tae::{Engine, InputProvider, OutputConfig, SeekableInputStream};
use tokio::io::AsyncReadExt;
use tokio::runtime::{Builder as TokioRuntimeBuilder, Runtime as TokioRuntime};
use tokio::sync::Mutex as AsyncMutex;
use tracing::{info, warn};
use twilight_bridge::{
    BridgeError, BridgeSender, BridgeUri, CastDeviceInfo, ChromecastClient, DlnaClient,
    GroupCatalog, PlayerRemoteCommand, RemoteBrowseRequest, RemoteBrowseView, RemoteCoreRpcHandler,
    RemoteHttpServer, RemoteHttpServerConfig, SyncGroupDescriptor, SyncGroupEngine,
    SyncGroupEngineState, SyncGroupMemberOutput, bridge_capture_device,
};
use twilight_db::library::{
    LibraryPagedReader, LibraryQuery, SortDirection, TrackRecord, get_track_by_id,
    query_window_snapshot,
};
use twilight_db::personal::{get_playlist_items, list_playlists};
use twilight_db::queue::{QueueInsertItem, read_queue_page};
use twilight_network::{
    AdapterRegistry, CredentialCodec, DefaultVaultCodec, NetworkByteStream, NetworkEntry,
    NetworkLibraryStore, NetworkPlaybackMode, NetworkPlaybackPlan, NetworkSourceSession,
    NetworkSourcesManager, PodcastEpisode, PodcastService, PodcastSubscription, RadioBrowserClient,
    RadioBrowserStation, RadioService, RadioStation,
};
use twilight_plugins::ncm::listening::ReportListeningFn;
use twilight_plugins::runtime::host_api::async_trait_shim::BoxFuture as PluginBoxFuture;
use twilight_plugins::runtime::manager::{
    DEFAULT_ACTIVATION_TIMEOUT_MS, DEFAULT_JS_MEMORY_LIMIT_BYTES, DEFAULT_JS_STACK_SIZE_BYTES,
    DEFAULT_RPC_TIMEOUT_MS, SandboxLaunchConfig,
};
use twilight_plugins::types::{TwilightMediaProviderCapability, TwilightPluginSource};
use twilight_plugins::{
    CoreNcmCloudTransferService, CoreNcmListeningSync, ExperienceActionEvent, ExperienceUiSchema,
    HostServices, INTERNAL_NCM_PLUGIN_ID, NcmGatewayConfig, NcmGatewayResponse,
    NcmListeningReportInput, NcmListeningReportOutcome, NcmSongCache, OverlayNotification,
    PluginError, PluginManager, PluginManagerConfig, PluginStartupPlan, PluginStatePersistence,
    ProxyAwareHttpClient, ProxyConfig as PluginProxyConfig, ProxyMode as PluginProxyMode,
    PureRustNcmGateway, QishuiAuthBridge, SandboxedPluginInstance,
    TwilightMediaProviderRegistration, TwilightPluginDescriptor, TwilightPluginStateRecord,
    TwilightPluginStatus, TwilightPluginType,
};

use crate::analytics::{ResolvedTrackLyricsSession, TrackLyricsRequest};
use crate::app_core::{AppCore, AppCorePaths};
use crate::error::{CoreError, CoreResult};
use crate::playback::{PlaybackCoordinatorState, PlaybackTransportState};
use crate::settings::{AppSettings, NcmPlaybackQuality, PlaybackOrderMode, ProxyMode};

const MAX_EXPERIENCE_OVERLAY_NOTIFICATIONS: usize = 64;
const MAX_EXPERIENCE_HOST_EVENTS: usize = 256;

/// URI scheme used to feed `twilight-network` entries directly through [`CoreNetworkInputProvider`].
pub const TWILIGHT_NETWORK_URI_SCHEME: &str = "twilight-network://";

/// Builds a canonical `twilight-network://entry/<profile_id>/<entry_id>` URI for queue items.
#[must_use]
pub fn build_network_entry_uri(profile_id: &str, entry_id: &str, stream_only: bool) -> String {
    let base = format!("twilight-network://entry/{profile_id}/{entry_id}");
    if stream_only {
        format!("{base}?stream=1")
    } else {
        base
    }
}

/// Parses `twilight-network://entry/<profile_id>/<entry_id>` (or `twilight-network://<profile_id>/<entry_id>`).
/// Returns `Some((profile_id, entry_id, force_stream))` if well-formed.
#[must_use]
pub fn parse_network_entry_uri(uri: &str) -> Option<(String, String, bool)> {
    let trimmed = uri.trim();
    let rest = trimmed.strip_prefix(TWILIGHT_NETWORK_URI_SCHEME)?;
    let (path_part, query_part) = match rest.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rest, None),
    };
    let segments: Vec<&str> = path_part
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let (profile_id, entry_id) = match segments.as_slice() {
        ["entry", pid, eid] => (*pid, *eid),
        [pid, eid] => (*pid, *eid),
        _ => return None,
    };
    let force_stream = query_part
        .map(|q| {
            q.split('&')
                .any(|kv| matches!(kv, "stream=1" | "stream=true" | "mode=stream"))
        })
        .unwrap_or(false);
    Some((profile_id.to_string(), entry_id.to_string(), force_stream))
}

/// Configuration for constructing or bootstrapping a [`TwilightRuntime`].
#[derive(Clone)]
pub struct TwilightRuntimeConfig {
    /// Core SQLite/settings/cache filesystem paths.
    pub paths: AppCorePaths,
    /// Optional live native `tae::Engine`.
    pub native_engine: Option<Arc<Engine>>,
    /// Explicit user-installed plugins directory (`<data_dir>/plugins` default).
    pub plugins_dir: Option<PathBuf>,
    /// Explicit bundled plugins directory (`resources/plugins` auto-discovered if `None`).
    pub bundled_plugins_dir: Option<PathBuf>,
    /// Explicit plugin storage/logs root (`<data_dir>/plugin-data` default).
    pub plugin_data_root: Option<PathBuf>,
    /// Optional custom credential codec (defaults to [`DefaultVaultCodec`]; tests may use `InMemoryVaultCodec`).
    pub network_vault: Option<Arc<dyn CredentialCodec>>,
    /// Optional custom network adapter registry (defaults to [`AdapterRegistry::with_defaults`]).
    pub network_registry: Option<AdapterRegistry>,
    /// Optional explicit proxy configuration (derived from `AppSettings` when `None`).
    pub proxy: Option<PluginProxyConfig>,
    /// NetEase gateway configuration (upstream domains / loopback permission / OS header).
    pub ncm_gateway_config: NcmGatewayConfig,
    /// Optional custom Radio-Browser mirror URLs (useful for loopback tests).
    pub radio_mirrors: Option<Vec<String>>,
    /// Allow plaintext HTTP onto `127.0.0.1` / `localhost` in plugins & NCM cache (for loopback tests).
    pub allow_loopback_http: bool,
    /// Whether `initialize_async` auto-activates discovered bundled provider plugins (default `true`).
    pub auto_activate_bundled_providers: bool,
    /// Idle plugin hibernation timeout in milliseconds (`5 * 60_000` default).
    pub plugin_idle_hibernate_ms: u64,
    /// Path to `audio-sync-groups.json` (`<data_dir>/audio-sync-groups.json` default).
    pub sync_groups_catalog_path: Option<PathBuf>,
    /// Path to `remote-trusted-devices.json` (`<data_dir>/remote-trusted-devices.json` default).
    pub remote_trust_store_path: Option<PathBuf>,
    /// Optional static web directory served by [`RemoteHttpServer`].
    pub remote_static_root: Option<PathBuf>,
    /// Display name advertised by LAN Remote Control (`"Twilight Echo"` default).
    pub remote_server_name: String,
    /// Whether official NetEase webpage fallback login is advertised inside `ncm-provider`.
    pub official_ncm_login_available: bool,
    /// Run incremental read-only legacy `%APPDATA%\TwilightEcho` sync on boot (default `true` for `new`, `false` for `isolated`).
    pub legacy_sync_on_boot: bool,
}

impl TwilightRuntimeConfig {
    /// Builds defaults for the supplied [`AppCorePaths`] and optional [`tae::Engine`].
    pub fn new(paths: AppCorePaths, native_engine: Option<Arc<Engine>>) -> Self {
        Self {
            paths,
            native_engine,
            plugins_dir: None,
            bundled_plugins_dir: None,
            plugin_data_root: None,
            network_vault: None,
            network_registry: None,
            proxy: None,
            ncm_gateway_config: NcmGatewayConfig::default(),
            radio_mirrors: None,
            allow_loopback_http: false,
            auto_activate_bundled_providers: true,
            plugin_idle_hibernate_ms: 5 * 60_000,
            sync_groups_catalog_path: None,
            remote_trust_store_path: None,
            remote_static_root: None,
            remote_server_name: "Twilight Echo".to_string(),
            official_ncm_login_available: true,
            legacy_sync_on_boot: true,
        }
    }

    /// Creates an isolated runtime config rooted under `root_dir` suitable for automated tests.
    pub fn isolated(root_dir: impl AsRef<Path>, native_engine: Option<Arc<Engine>>) -> Self {
        let mut cfg = Self::new(AppCorePaths::isolated(root_dir), native_engine);
        cfg.legacy_sync_on_boot = false;
        cfg
    }
}

/// Podcast search result associating an episode with its parent subscription.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedPodcastSearchHit {
    pub subscription_id: String,
    pub subscription_title: String,
    pub episode: PodcastEpisode,
}

/// Streaming provider search result returned from a plugin media provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedProviderSearchHit {
    pub plugin_id: String,
    pub provider_id: String,
    pub items: Vec<Value>,
    pub total: usize,
}

/// Options controlling [`TwilightRuntime::search_unified`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedSearchOptions {
    pub query: String,
    pub local_limit: usize,
    pub network_limit: usize,
    pub radio_limit: usize,
    pub podcast_limit: usize,
    pub provider_limit: usize,
    pub include_radio_browser: bool,
    pub provider_ids: Option<Vec<String>>,
}

impl Default for UnifiedSearchOptions {
    fn default() -> Self {
        Self {
            query: String::new(),
            local_limit: 50,
            network_limit: 50,
            radio_limit: 25,
            podcast_limit: 25,
            provider_limit: 30,
            include_radio_browser: false,
            provider_ids: None,
        }
    }
}

/// Combined search output across local SQLite, network sources, radio, podcasts, and plugins.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedSearchResults {
    pub query: String,
    pub local_tracks: Vec<TrackRecord>,
    pub network_entries: Vec<NetworkEntry>,
    pub saved_radio_stations: Vec<RadioStation>,
    pub remote_radio_stations: Vec<RadioBrowserStation>,
    pub podcast_episodes: Vec<UnifiedPodcastSearchHit>,
    pub provider_hits: Vec<UnifiedProviderSearchHit>,
}

/// Active output zone currently driven by [`TwilightRuntime`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ActiveAudioZone {
    /// Local native `tae::Engine` WASAPI/ASIO/Auto audio device.
    #[default]
    Local,
    /// Remote `twilight-bridge://` TLS PCM/DoP/DSD receiver.
    Bridge {
        uri: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device_name: Option<String>,
        capture_device: String,
        sample_rate: u32,
        channels: u32,
    },
    /// Multi-room synchronized Sync Group (`SyncGroupEngine`).
    SyncGroup {
        group_id: String,
        group_name: String,
    },
    /// UPnP/DLNA AVTransport renderer.
    Dlna { device: CastDeviceInfo },
    /// Google Cast / Chromecast TLS receiver.
    Chromecast {
        name: String,
        host: String,
        port: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usn: Option<String>,
    },
}

/// Registered declarative GPUI UI schema pushed by a plugin (`(plugin_id, experience_id)`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredExperienceSchema {
    pub plugin_id: String,
    pub experience_id: String,
    pub schema: ExperienceUiSchema,
    pub updated_at_ms: i64,
}

/// Overlay notification recorded via `HostServices::register_overlay_notification`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedOverlayNotification {
    pub notification: OverlayNotification,
    pub received_at_ms: i64,
}

/// Host event emitted by a plugin via `HostServices::emit_host_event`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedHostEvent {
    pub plugin_id: String,
    pub event: String,
    pub payload: Value,
    pub emitted_at_ms: i64,
}

/// Hosts declarative GPUI experience schemas, overlay notifications, host events,
/// and interactive sandbox sessions for `onExperienceAction` / command invocation.
pub struct DeclarativeExperienceHost {
    schemas: SyncRwLock<BTreeMap<(String, String), StoredExperienceSchema>>,
    notifications: SyncMutex<VecDeque<RecordedOverlayNotification>>,
    events: SyncMutex<VecDeque<RecordedHostEvent>>,
    interactive_instances: AsyncMutex<BTreeMap<String, Arc<SandboxedPluginInstance>>>,
}

impl Default for DeclarativeExperienceHost {
    fn default() -> Self {
        Self::new()
    }
}

impl DeclarativeExperienceHost {
    /// Creates an empty declarative experience host store.
    pub fn new() -> Self {
        Self {
            schemas: SyncRwLock::new(BTreeMap::new()),
            notifications: SyncMutex::new(VecDeque::new()),
            events: SyncMutex::new(VecDeque::new()),
            interactive_instances: AsyncMutex::new(BTreeMap::new()),
        }
    }

    pub fn upsert_schema(&self, plugin_id: &str, experience_id: &str, schema: ExperienceUiSchema) {
        let entry = StoredExperienceSchema {
            plugin_id: plugin_id.to_string(),
            experience_id: experience_id.to_string(),
            schema,
            updated_at_ms: now_epoch_ms(),
        };
        self.schemas
            .write()
            .insert((plugin_id.to_string(), experience_id.to_string()), entry);
    }

    pub fn push_notification(&self, notification: OverlayNotification) {
        let mut queue = self.notifications.lock();
        if queue.len() >= MAX_EXPERIENCE_OVERLAY_NOTIFICATIONS {
            queue.pop_front();
        }
        queue.push_back(RecordedOverlayNotification {
            notification,
            received_at_ms: now_epoch_ms(),
        });
    }

    pub fn record_event(&self, plugin_id: &str, event: &str, payload: Value) {
        let mut queue = self.events.lock();
        if queue.len() >= MAX_EXPERIENCE_HOST_EVENTS {
            queue.pop_front();
        }
        queue.push_back(RecordedHostEvent {
            plugin_id: plugin_id.to_string(),
            event: event.to_string(),
            payload,
            emitted_at_ms: now_epoch_ms(),
        });
    }

    /// Lists all active declarative experience schemas registered by plugins.
    pub fn list_schemas(&self) -> Vec<StoredExperienceSchema> {
        self.schemas.read().values().cloned().collect()
    }

    /// Fetches a specific experience schema if registered.
    pub fn get_schema(
        &self,
        plugin_id: &str,
        experience_id: &str,
    ) -> Option<StoredExperienceSchema> {
        self.schemas
            .read()
            .get(&(plugin_id.to_string(), experience_id.to_string()))
            .cloned()
    }

    /// Drains pending overlay notifications queued by plugins.
    pub fn drain_notifications(&self) -> Vec<RecordedOverlayNotification> {
        let mut queue = self.notifications.lock();
        queue.drain(..).collect()
    }

    /// Returns a snapshot of recent host events emitted by plugins.
    pub fn recent_events(&self) -> Vec<RecordedHostEvent> {
        self.events.lock().iter().cloned().collect()
    }

    pub async fn shutdown_interactive_sessions(&self) {
        let sessions: Vec<Arc<SandboxedPluginInstance>> = {
            let mut guard = self.interactive_instances.lock().await;
            let keys: Vec<String> = guard.keys().cloned().collect();
            let mut out = Vec::with_capacity(keys.len());
            for k in keys {
                if let Some(inst) = guard.remove(&k) {
                    out.push(inst);
                }
            }
            out
        };
        for inst in sessions {
            inst.shutdown().await;
        }
    }
}

struct IoRuntimeGuard {
    handle: tokio::runtime::Handle,
    runtime: SyncMutex<Option<TokioRuntime>>,
}

impl IoRuntimeGuard {
    fn new(runtime: TokioRuntime) -> Arc<Self> {
        let handle = runtime.handle().clone();
        Arc::new(Self {
            handle,
            runtime: SyncMutex::new(Some(runtime)),
        })
    }

    fn spawn<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.handle.spawn(fut);
    }

    fn run_blocking<F, T>(&self, fut: F) -> Option<T>
    where
        F: std::future::Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        if tokio::runtime::Handle::try_current().is_ok() {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            self.handle.spawn(async move {
                let out = fut.await;
                let _ = tx.send(out);
            });
            rx.recv().ok()
        } else {
            Some(self.handle.block_on(fut))
        }
    }
}

impl Drop for IoRuntimeGuard {
    fn drop(&mut self) {
        if let Some(rt) = self.runtime.lock().take() {
            if tokio::runtime::Handle::try_current().is_ok() {
                rt.shutdown_background();
            } else {
                drop(rt);
            }
        }
    }
}

/// Custom [`tae::InputProvider`] serving `twilight-network://` URIs via local disk cache or
/// streaming [`NetworkSourceSession::read_stream`] through a dedicated async I/O runtime.
pub struct CoreNetworkInputProvider {
    network_sources: Arc<NetworkSourcesManager>,
    library_store: NetworkLibraryStore,
    entries_cache: Arc<SyncRwLock<HashMap<String, NetworkEntry>>>,
    io_runtime: Arc<IoRuntimeGuard>,
}

impl CoreNetworkInputProvider {
    fn new(
        network_sources: Arc<NetworkSourcesManager>,
        library_store: NetworkLibraryStore,
        entries_cache: Arc<SyncRwLock<HashMap<String, NetworkEntry>>>,
        io_runtime: Arc<IoRuntimeGuard>,
    ) -> Self {
        Self {
            network_sources,
            library_store,
            entries_cache,
            io_runtime,
        }
    }

    fn run_io_static<F, T>(&self, fut: F) -> Option<T>
    where
        F: std::future::Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        self.io_runtime.run_blocking(fut)
    }

    fn lookup_entry(&self, profile_id: &str, entry_id: &str) -> Option<NetworkEntry> {
        let key = network_entry_cache_key(profile_id, entry_id);
        if let Some(hit) = self.entries_cache.read().get(&key).cloned() {
            return Some(hit);
        }

        let store = self.library_store.clone();
        let loaded = self
            .run_io_static(async move { store.load_all().await })?
            .ok()?;
        let mut cache = self.entries_cache.write();
        let mut found = None;
        for (pid, lib) in loaded {
            for entry in lib.entries {
                if pid == profile_id && entry.id == entry_id {
                    found = Some(entry.clone());
                }
                cache.insert(network_entry_cache_key(&pid, &entry.id), entry);
            }
        }
        found
    }

    /// Resolves and opens `uri` as a [`SeekableInputStream`] outside or inside an async context.
    pub fn open_network_stream(&self, uri: &str) -> Option<Box<dyn SeekableInputStream>> {
        let (profile_id, entry_id, force_stream) = parse_network_entry_uri(uri)?;
        let entry = self.lookup_entry(&profile_id, &entry_id)?;

        if !force_stream {
            let mgr = Arc::clone(&self.network_sources);
            let entry_cached = entry.clone();
            if let Some(Ok(NetworkPlaybackPlan {
                mode: NetworkPlaybackMode::CachedFile,
                local_path: Some(path),
                ..
            })) =
                self.run_io_static(async move { mgr.resolve_playback(&entry_cached, true).await })
                && let Ok(local_stream) = LocalFileSeekableStream::open(path)
            {
                return Some(Box::new(local_stream));
            }
        }

        let mgr = Arc::clone(&self.network_sources);
        let pid = entry.profile_id.clone();
        let remote_path = entry.remote_path.clone();
        let opened = self.run_io_static(async move {
            let session = mgr.open_session(&pid).await.ok()?;
            let initial_stream = session.read_stream(&remote_path, 0).await.ok()?;
            Some((session, initial_stream))
        })?;
        let (session, initial_stream) = opened?;

        Some(Box::new(RemoteSessionSeekableStream {
            entry,
            session: Arc::from(session),
            state: SyncMutex::new(RemoteStreamCursor {
                stream: Some(initial_stream),
                cursor_pos: 0,
            }),
            io_runtime: Arc::clone(&self.io_runtime),
            cancelled: Arc::new(AtomicBool::new(false)),
        }))
    }
}

impl InputProvider for CoreNetworkInputProvider {
    fn open(&self, source: &str) -> Option<Box<dyn SeekableInputStream>> {
        if !source.trim_start().starts_with(TWILIGHT_NETWORK_URI_SCHEME) {
            return None;
        }
        self.open_network_stream(source)
    }
}

struct LocalFileSeekableStream {
    path: PathBuf,
    size_bytes: i64,
    file: SyncMutex<File>,
    cancelled: AtomicBool,
}

impl LocalFileSeekableStream {
    fn open(path: PathBuf) -> std::io::Result<Self> {
        let mut file = File::open(&path)?;
        let len = file.seek(SeekFrom::End(0))? as i64;
        file.seek(SeekFrom::Start(0))?;
        Ok(Self {
            path,
            size_bytes: len,
            file: SyncMutex::new(file),
            cancelled: AtomicBool::new(false),
        })
    }
}

impl SeekableInputStream for LocalFileSeekableStream {
    fn size(&self) -> i64 {
        self.size_bytes
    }

    fn read_at(&self, offset: u64, dst: &mut [u8]) -> i32 {
        if self.cancelled.load(Ordering::Acquire) {
            return -1;
        }
        let mut guard = self.file.lock();
        if guard.seek(SeekFrom::Start(offset)).is_err() {
            return -1;
        }
        match guard.read(dst) {
            Ok(n) => i32::try_from(n).unwrap_or(i32::MAX),
            Err(_) => -1,
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    fn local_path(&self) -> Option<&Path> {
        Some(&self.path)
    }
}

struct RemoteStreamCursor {
    stream: Option<NetworkByteStream>,
    cursor_pos: u64,
}

struct RemoteSessionSeekableStream {
    entry: NetworkEntry,
    session: Arc<dyn NetworkSourceSession>,
    state: SyncMutex<RemoteStreamCursor>,
    io_runtime: Arc<IoRuntimeGuard>,
    cancelled: Arc<AtomicBool>,
}

impl SeekableInputStream for RemoteSessionSeekableStream {
    fn size(&self) -> i64 {
        self.entry
            .size_bytes
            .and_then(|s| i64::try_from(s).ok())
            .unwrap_or(-1)
    }

    fn read_at(&self, offset: u64, dst: &mut [u8]) -> i32 {
        if self.cancelled.load(Ordering::Acquire) {
            return -1;
        }
        if dst.is_empty() {
            return 0;
        }
        let mut guard = self.state.lock();
        let RemoteStreamCursor { stream, cursor_pos } = &mut *guard;
        if *cursor_pos != offset || stream.is_none() {
            *stream = None;
            let session = Arc::clone(&self.session);
            let remote_path = self.entry.remote_path.clone();
            let Some(reopened) = self
                .io_runtime
                .run_blocking(async move { session.read_stream(&remote_path, offset).await })
            else {
                return -1;
            };
            match reopened {
                Ok(next_stream) => {
                    *stream = Some(next_stream);
                    *cursor_pos = offset;
                }
                Err(_) => return -1,
            }
        }

        let Some(mut active_stream) = stream.take() else {
            return -1;
        };

        let wanted = dst.len();
        let cancelled = Arc::clone(&self.cancelled);
        let Some((returned_stream, total, read_res)) = self.io_runtime.run_blocking(async move {
            let mut buf = vec![0u8; wanted];
            let mut total = 0usize;
            while total < wanted {
                if cancelled.load(Ordering::Acquire) {
                    return (Some(active_stream), total, Err(()));
                }
                match active_stream.read(&mut buf[total..]).await {
                    Ok(0) => break,
                    Ok(n) => total += n,
                    Err(_) => return (None, total, Ok(buf)),
                }
            }
            (Some(active_stream), total, Ok(buf))
        }) else {
            return -1;
        };

        *stream = returned_stream;
        match read_res {
            Ok(buf) => {
                if total > 0 {
                    dst[..total].copy_from_slice(&buf[..total]);
                    *cursor_pos = cursor_pos.saturating_add(total as u64);
                }
                i32::try_from(total).unwrap_or(i32::MAX)
            }
            Err(()) => -1,
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Drop for RemoteSessionSeekableStream {
    fn drop(&mut self) {
        let session = Arc::clone(&self.session);
        self.io_runtime.spawn(async move {
            let _ = session.close().await;
        });
    }
}

struct TwilightRuntimeHostServices {
    app: Arc<AppCore>,
    experience_host: Arc<DeclarativeExperienceHost>,
}

impl HostServices for TwilightRuntimeHostServices {
    fn player_get_state(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async { Ok(build_player_state_json(&self.app.playback().snapshot())) })
    }

    fn player_play(
        &self,
        track: Option<Value>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let res = if let Some(track_val) = track {
                play_track_value_on_app(&self.app, &track_val)
            } else {
                self.app.playback().play()
            };
            res.map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_pause(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.app
                .playback()
                .pause()
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_next(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.app
                .playback()
                .next(true)
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_previous(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.app
                .playback()
                .previous(true)
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_seek(
        &self,
        position_ms: u64,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.app
                .playback()
                .seek(position_ms as f64 / 1_000.0)
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_set_volume(
        &self,
        volume: f64,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.app
                .playback()
                .set_volume(volume)
                .map(|vol| json!({ "volume": vol }))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn library_get_tracks(
        &self,
        query: Option<Value>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let offset = query
                .as_ref()
                .and_then(|v| v.get("offset"))
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let limit = query
                .as_ref()
                .and_then(|v| v.get("limit"))
                .and_then(Value::as_u64)
                .unwrap_or(100)
                .clamp(1, 500) as usize;
            let search = query
                .as_ref()
                .and_then(|v| v.get("search"))
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let q = LibraryQuery {
                search,
                direction: SortDirection::Asc,
                ..Default::default()
            };
            let snap = query_window_snapshot(self.app.db(), &q)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            let page = LibraryPagedReader::default()
                .hydrate_window(self.app.db(), &snap, offset, limit)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            serde_json::to_value(&page.items).map_err(Into::into)
        })
    }

    fn library_search(
        &self,
        keyword: String,
        limit: Option<usize>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let capped = limit.unwrap_or(50).clamp(1, 500);
            let q = LibraryQuery {
                search: Some(keyword),
                direction: SortDirection::Asc,
                ..Default::default()
            };
            let snap = query_window_snapshot(self.app.db(), &q)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            let page = LibraryPagedReader::default()
                .hydrate_window(self.app.db(), &snap, 0, capped)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            serde_json::to_value(&page.items).map_err(Into::into)
        })
    }

    fn library_get_playlists(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            let pls =
                list_playlists(self.app.db()).map_err(|e| PluginError::Runtime(e.to_string()))?;
            serde_json::to_value(&pls).map_err(Into::into)
        })
    }

    fn register_overlay_notification(
        &self,
        notif: OverlayNotification,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        Box::pin(async move {
            self.experience_host.push_notification(notif);
            Ok(())
        })
    }

    fn push_experience_schema(
        &self,
        plugin_id: &str,
        experience_id: &str,
        schema: ExperienceUiSchema,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        let eid = experience_id.to_string();
        Box::pin(async move {
            self.experience_host.upsert_schema(&pid, &eid, schema);
            Ok(())
        })
    }

    fn emit_host_event(
        &self,
        plugin_id: &str,
        event: &str,
        payload: Value,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        let ev = event.to_string();
        Box::pin(async move {
            self.experience_host.record_event(&pid, &ev, payload);
            Ok(())
        })
    }
}

struct ActiveSyncGroupSession {
    group_id: String,
    group_name: String,
    engine: SyncGroupEngine,
}

/// Integrated Zone / Bridge / Cast / LAN Remote manager inside [`TwilightRuntime`].
pub struct ZoneRuntimeManager {
    catalog_path: PathBuf,
    catalog: SyncRwLock<GroupCatalog>,
    active_zone: SyncRwLock<ActiveAudioZone>,
    bridge_sender: AsyncMutex<Option<BridgeSender>>,
    sync_group: AsyncMutex<Option<ActiveSyncGroupSession>>,
    dlna: DlnaClient,
    chromecast: AsyncMutex<Option<ChromecastClient>>,
    remote_server: AsyncMutex<Option<RemoteHttpServer>>,
}

impl ZoneRuntimeManager {
    fn load(catalog_path: PathBuf) -> CoreResult<Self> {
        let catalog = GroupCatalog::load_or_empty(&catalog_path)?;
        Ok(Self {
            catalog_path,
            catalog: SyncRwLock::new(catalog),
            active_zone: SyncRwLock::new(ActiveAudioZone::Local),
            bridge_sender: AsyncMutex::new(None),
            sync_group: AsyncMutex::new(None),
            dlna: DlnaClient::new(),
            chromecast: AsyncMutex::new(None),
            remote_server: AsyncMutex::new(None),
        })
    }

    /// Returns the currently active playback zone.
    pub fn active_zone(&self) -> ActiveAudioZone {
        self.active_zone.read().clone()
    }

    /// Lists persisted multi-room Sync Group definitions.
    pub fn list_sync_groups(&self) -> Vec<SyncGroupDescriptor> {
        self.catalog.read().groups.clone()
    }

    /// Saves or updates a validated Sync Group in `audio-sync-groups.json`.
    pub fn save_sync_group(&self, descriptor: SyncGroupDescriptor) -> CoreResult<()> {
        let mut guard = self.catalog.write();
        guard.upsert(descriptor)?;
        guard.save_atomic(&self.catalog_path)?;
        Ok(())
    }

    /// Removes a Sync Group by ID and updates `audio-sync-groups.json` if found.
    pub fn remove_sync_group(&self, group_id: &str) -> CoreResult<bool> {
        let mut guard = self.catalog.write();
        let removed = guard.remove(group_id);
        if removed {
            guard.save_atomic(&self.catalog_path)?;
        }
        Ok(removed)
    }

    /// Accesses the shared [`DlnaClient`] for discovery and UPnP SOAP control.
    pub fn dlna_client(&self) -> &DlnaClient {
        &self.dlna
    }

    async fn release_remote_zone_transports(&self) {
        if let Some(mut sender) = self.bridge_sender.lock().await.take() {
            sender.close().await;
        }
        if let Some(mut group) = self.sync_group.lock().await.take() {
            let _ = group.engine.pause().await;
        }
        if let Some(mut cast) = self.chromecast.lock().await.take() {
            cast.close().await;
        }
    }
}

/// Top-level unified domain hub binding [`AppCore`] to `twilight-network`, `twilight-plugins`,
/// `twilight-bridge`, `tae`, `twilight-db`, `twilight-media`, and `twilight-theme`.
pub struct TwilightRuntime {
    config: TwilightRuntimeConfig,
    app: Arc<AppCore>,
    network_sources: Arc<NetworkSourcesManager>,
    network_library_store: NetworkLibraryStore,
    network_entries_cache: Arc<SyncRwLock<HashMap<String, NetworkEntry>>>,
    network_input_provider: Arc<CoreNetworkInputProvider>,
    radio: RadioService,
    radio_browser: RadioBrowserClient,
    podcasts: PodcastService,
    http: ProxyAwareHttpClient,
    ncm_gateway: PureRustNcmGateway,
    ncm_listening_sync: CoreNcmListeningSync,
    ncm_song_cache: NcmSongCache,
    ncm_cloud_transfer: CoreNcmCloudTransferService,
    qishui_auth: QishuiAuthBridge,
    plugin_manager: Arc<PluginManager>,
    experience_host: Arc<DeclarativeExperienceHost>,
    zones: Arc<ZoneRuntimeManager>,
}

impl TwilightRuntime {
    /// Synchronously constructs a [`TwilightRuntime`] hub, wiring [`AppCore`],
    /// [`NetworkSourcesManager`], [`CoreNetworkInputProvider`] (`tae::InputProvider`),
    /// [`RadioService`], [`PodcastService`], [`PluginManager`], [`PureRustNcmGateway`],
    /// and [`ZoneRuntimeManager`].
    pub fn new(config: TwilightRuntimeConfig) -> CoreResult<Arc<Self>> {
        let app = AppCore::bootstrap(
            config.paths.clone(),
            config.native_engine.clone(),
            config.legacy_sync_on_boot,
        )?;
        let settings = app.settings().snapshot();

        let io_runtime = IoRuntimeGuard::new(
            TokioRuntimeBuilder::new_multi_thread()
                .worker_threads(2)
                .thread_name("twilight-net-io")
                .enable_all()
                .build()?,
        );

        let vault: Arc<dyn CredentialCodec> = config
            .network_vault
            .clone()
            .unwrap_or_else(|| Arc::new(DefaultVaultCodec::default()));
        let registry = config
            .network_registry
            .clone()
            .unwrap_or_else(AdapterRegistry::with_defaults);

        let network_root = config.paths.data_dir.join("network-sources");
        let network_library_path = network_root.join("library.json");
        let network_sources = Arc::new(NetworkSourcesManager::new(
            network_root.join("profiles.json"),
            &network_library_path,
            config.paths.cache_dir.join("network-cache"),
            &config.paths.cover_cache_dir,
            vault,
            registry,
        ));
        let network_library_store = NetworkLibraryStore::new(&network_library_path);
        let network_entries_cache = Arc::new(SyncRwLock::new(HashMap::new()));
        let network_input_provider = Arc::new(CoreNetworkInputProvider::new(
            Arc::clone(&network_sources),
            network_library_store.clone(),
            Arc::clone(&network_entries_cache),
            Arc::clone(&io_runtime),
        ));
        if let Err(err) = app
            .playback()
            .set_input_provider(Some(network_input_provider.clone()))
        {
            warn!("failed registering CoreNetworkInputProvider on tae::Engine: {err}");
        }

        let radio = RadioService::new(config.paths.data_dir.join("radio-stations.json"));
        let radio_browser = match config.radio_mirrors {
            Some(ref mirrors) if !mirrors.is_empty() => {
                RadioBrowserClient::with_mirrors(mirrors.clone())?
            }
            _ => RadioBrowserClient::new()?,
        };
        let podcasts =
            PodcastService::new(config.paths.data_dir.join("podcast-subscriptions.json"))?;

        let proxy_cfg = config
            .proxy
            .clone()
            .unwrap_or_else(|| build_proxy_config(&settings));
        let http = ProxyAwareHttpClient::new(proxy_cfg)?;

        let mut gateway_cfg = config.ncm_gateway_config.clone();
        if config.allow_loopback_http {
            gateway_cfg.allow_loopback_http = true;
        }
        let ncm_gateway = PureRustNcmGateway::new(http.clone(), gateway_cfg);
        let ncm_listening_sync = CoreNcmListeningSync::new();
        let ncm_song_cache = NcmSongCache::new(config.paths.cache_dir.join("ncm-cache"))
            .with_allow_loopback_http(config.allow_loopback_http);
        let ncm_cloud_transfer = CoreNcmCloudTransferService::new(ncm_gateway.clone());

        let experience_host = Arc::new(DeclarativeExperienceHost::new());
        let host_services: Arc<dyn HostServices> = Arc::new(TwilightRuntimeHostServices {
            app: Arc::clone(&app),
            experience_host: Arc::clone(&experience_host),
        });

        let plugins_dir = config
            .plugins_dir
            .clone()
            .unwrap_or_else(|| config.paths.data_dir.join("plugins"));
        let bundled_plugins_dir = config
            .bundled_plugins_dir
            .clone()
            .or_else(resolve_default_bundled_plugins_dir);
        let plugin_data_root = config
            .plugin_data_root
            .clone()
            .unwrap_or_else(|| config.paths.data_dir.join("plugin-data"));
        let plugin_cfg = PluginManagerConfig {
            plugins_dir,
            bundled_plugins_dir,
            state_file: plugin_data_root.join("plugin-states.json"),
            data_root: plugin_data_root,
            host_version: crate::CoreRuntimeInfo::default().app_version.to_string(),
            allow_loopback_http: config.allow_loopback_http,
            idle_hibernate_ms: config.plugin_idle_hibernate_ms,
            official_ncm_login_available: config.official_ncm_login_available,
        };
        let plugin_manager = Arc::new(PluginManager::new(
            plugin_cfg,
            http.clone(),
            ncm_gateway.clone(),
            Some(host_services),
        ));
        let qishui_auth = plugin_manager.qishui_auth().clone();

        let sync_groups_catalog_path = config
            .sync_groups_catalog_path
            .clone()
            .unwrap_or_else(|| config.paths.data_dir.join("audio-sync-groups.json"));
        let zones = Arc::new(ZoneRuntimeManager::load(sync_groups_catalog_path)?);

        Ok(Arc::new(Self {
            config,
            app,
            network_sources,
            network_library_store,
            network_entries_cache,
            network_input_provider,
            radio,
            radio_browser,
            podcasts,
            http,
            ncm_gateway,
            ncm_listening_sync,
            ncm_song_cache,
            ncm_cloud_transfer,
            qishui_auth,
            plugin_manager,
            experience_host,
            zones,
        }))
    }

    /// Constructs [`TwilightRuntime`] and executes [`Self::initialize_async`]
    /// (plugin discovery + bundled NCM auto-bootstrap + initial network cache warm).
    pub async fn bootstrap(config: TwilightRuntimeConfig) -> CoreResult<Arc<Self>> {
        let rt = Self::new(config)?;
        rt.initialize_async().await?;
        Ok(rt)
    }

    /// Discovers plugins, optionally auto-activates bundled providers (`ncm-provider`),
    /// and pre-warms cached `network-sources/library.json` entries for immediate `InputProvider` opens.
    pub async fn initialize_async(&self) -> CoreResult<PluginStartupPlan> {
        self.warm_network_entries_cache().await;
        let plan = self.plugin_manager.discover_plugins().await?;
        if self.config.auto_activate_bundled_providers {
            let descriptors = self.plugin_manager.list_descriptors().await;
            for desc in descriptors {
                if desc.built_in
                    && desc.enabled
                    && desc
                        .manifest
                        .plugin_type
                        .contains(&TwilightPluginType::Provider)
                {
                    if let Err(err) = self
                        .plugin_manager
                        .ensure_plugin_active(&desc.manifest.id)
                        .await
                    {
                        warn!(
                            "auto-activation skipped/failed for bundled provider {}: {err}",
                            desc.manifest.id
                        );
                    } else {
                        info!("bootstrapped bundled provider plugin {}", desc.manifest.id);
                    }
                }
            }
        }
        Ok(plan)
    }

    /// Underlying [`AppCore`] orchestrator.
    pub fn app(&self) -> &Arc<AppCore> {
        &self.app
    }

    /// Multi-protocol network sources manager (WebDAV, FTP, FTPS, SFTP, SCP, SMB, NFS, DLNA).
    pub fn network_sources(&self) -> &Arc<NetworkSourcesManager> {
        &self.network_sources
    }

    /// Registered custom `tae::InputProvider` serving `twilight-network://` URIs.
    pub fn network_input_provider(&self) -> &Arc<CoreNetworkInputProvider> {
        &self.network_input_provider
    }

    /// Saved radio station store (`radio-stations.json`).
    pub fn radio(&self) -> &RadioService {
        &self.radio
    }

    /// Remote Radio-Browser API client.
    pub fn radio_browser(&self) -> &RadioBrowserClient {
        &self.radio_browser
    }

    /// Podcast RSS/Atom subscription manager (`podcast-subscriptions.json`).
    pub fn podcasts(&self) -> &PodcastService {
        &self.podcasts
    }

    /// Proxy-aware HTTP(S) + WebSocket client.
    pub fn http(&self) -> &ProxyAwareHttpClient {
        &self.http
    }

    /// Pure-Rust NetEase Cloud Music gateway (`WEAPI` / `EAPI` / `XEAPI` / `LINUXAPI`).
    pub fn ncm_gateway(&self) -> &PureRustNcmGateway {
        &self.ncm_gateway
    }

    /// Scrobble deduplicator enforcing the 10-second minimum play rule.
    pub fn ncm_listening_sync(&self) -> &CoreNcmListeningSync {
        &self.ncm_listening_sync
    }

    /// Canonical CDN disk cache & 30-second delayed prefetch manager.
    pub fn ncm_song_cache(&self) -> &NcmSongCache {
        &self.ncm_song_cache
    }

    /// NetEase Cloud Drive upload & download helper.
    pub fn ncm_cloud_transfer(&self) -> &CoreNcmCloudTransferService {
        &self.ncm_cloud_transfer
    }

    /// Qishui provider auth bridge.
    pub fn qishui_auth(&self) -> &QishuiAuthBridge {
        &self.qishui_auth
    }

    /// Zero-WebView2 `rquickjs` plugin host manager.
    pub fn plugin_manager(&self) -> &Arc<PluginManager> {
        &self.plugin_manager
    }

    /// Declarative GPUI plugin experience store, notifications, and interactive sessions.
    pub fn experience_host(&self) -> &Arc<DeclarativeExperienceHost> {
        &self.experience_host
    }

    /// Active audio zone, SyncGroup, Cast, and LAN Remote manager.
    pub fn zones(&self) -> &Arc<ZoneRuntimeManager> {
        &self.zones
    }

    // =========================================================================
    // 1. Network Sources, Radio & Podcasts Integration
    // =========================================================================

    /// Registers/updates entries in the fast lookup cache backing `twilight-network://` opens.
    pub fn cache_network_entries(&self, entries: &[NetworkEntry]) {
        let mut cache = self.network_entries_cache.write();
        for entry in entries {
            cache.insert(
                network_entry_cache_key(&entry.profile_id, &entry.id),
                entry.clone(),
            );
        }
    }

    async fn warm_network_entries_cache(&self) {
        if let Ok(all) = self.network_library_store.load_all().await {
            let mut cache = self.network_entries_cache.write();
            for (pid, lib) in all {
                for entry in lib.entries {
                    cache.insert(network_entry_cache_key(&pid, &entry.id), entry);
                }
            }
        }
    }

    /// Scans a remote network directory, persists entries into `library.json`, and updates lookup cache.
    pub async fn scan_network_directory(
        &self,
        profile_id: &str,
        remote_path: Option<&str>,
    ) -> CoreResult<twilight_network::NetworkScanReport> {
        let report = self
            .network_sources
            .scan_directory(profile_id, remote_path, None)
            .await?;
        self.warm_network_entries_cache().await;
        Ok(report)
    }

    /// Enqueues or plays a remote [`NetworkEntry`] through [`PlaybackCoordinator`].
    ///
    /// When `use_custom_input_uri` is `true`, queues `twilight-network://entry/...` so `tae::Engine`
    /// decodes through [`CoreNetworkInputProvider`] (`SeekableInputStream`); otherwise resolves
    /// `NetworkPlaybackPlan` upfront (direct URL or `.part`-resumed cached local file).
    pub async fn play_network_entry(
        &self,
        entry: &NetworkEntry,
        prefer_cache: bool,
        use_custom_input_uri: bool,
        auto_play: bool,
    ) -> CoreResult<(PlaybackCoordinatorState, Option<NetworkPlaybackPlan>)> {
        self.cache_network_entries(std::slice::from_ref(entry));
        let (source, plan_opt) = if use_custom_input_uri {
            (
                build_network_entry_uri(&entry.profile_id, &entry.id, !prefer_cache),
                None,
            )
        } else {
            let plan = self
                .network_sources
                .resolve_playback(entry, prefer_cache)
                .await?;
            let src = match plan.mode {
                NetworkPlaybackMode::CachedFile => plan
                    .local_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|| {
                        build_network_entry_uri(&entry.profile_id, &entry.id, false)
                    }),
                NetworkPlaybackMode::DirectUrl => plan
                    .url
                    .clone()
                    .unwrap_or_else(|| build_network_entry_uri(&entry.profile_id, &entry.id, true)),
                NetworkPlaybackMode::Stream => {
                    build_network_entry_uri(&entry.profile_id, &entry.id, true)
                }
            };
            (src, Some(plan))
        };

        let meta = entry.metadata.as_ref();
        let snap = json!({
            "source": source,
            "title": meta.and_then(|m| m.title.clone()).unwrap_or_else(|| entry.name.clone()),
            "artist": meta.and_then(|m| m.artist.clone()).unwrap_or_default(),
            "album": meta.and_then(|m| m.album.clone()).unwrap_or_default(),
            "duration": meta.and_then(|m| m.duration_secs).unwrap_or(0.0),
            "networkEntryId": entry.id,
            "profileId": entry.profile_id,
            "protocol": entry.protocol.as_str(),
        });
        let item = QueueInsertItem {
            track_id: format!("net:{}:{}", entry.profile_id, entry.id),
            snapshot_json: Some(snap.to_string()),
        };
        let state = self.app.playback().enqueue_items(&[item], auto_play)?;
        self.refresh_remote_snapshot().await;
        Ok((state, plan_opt))
    }

    /// Plays a saved [`RadioStation`] via [`PlaybackCoordinator`].
    pub async fn play_radio_station(
        &self,
        station: &RadioStation,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let snap = json!({
            "source": station.url,
            "title": station.name,
            "artist": station.country.clone().unwrap_or_else(|| "Live Radio".to_string()),
            "album": station.codec.clone().unwrap_or_default(),
            "duration": 0.0,
            "radioStationId": station.id,
        });
        let item = QueueInsertItem {
            track_id: format!("radio:{}", station.id),
            snapshot_json: Some(snap.to_string()),
        };
        let state = self.app.playback().enqueue_items(&[item], auto_play)?;
        self.refresh_remote_snapshot().await;
        Ok(state)
    }

    /// Queues or plays a specific [`PodcastEpisode`] from `subscription`.
    pub async fn play_podcast_episode(
        &self,
        subscription: &PodcastSubscription,
        episode: &PodcastEpisode,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let snap = json!({
            "source": episode.audio_url,
            "title": episode.title,
            "artist": subscription.author.clone().unwrap_or_else(|| subscription.title.clone()),
            "album": subscription.title,
            "duration": episode.duration_secs.unwrap_or(0) as f64,
            "podcastSubscriptionId": subscription.id,
            "podcastEpisodeId": episode.id,
        });
        let item = QueueInsertItem {
            track_id: format!("podcast:{}:{}", subscription.id, episode.id),
            snapshot_json: Some(snap.to_string()),
        };
        let state = self.app.playback().enqueue_items(&[item], auto_play)?;
        self.refresh_remote_snapshot().await;
        Ok(state)
    }

    // =========================================================================
    // 2. Unified Multi-Source Search
    // =========================================================================

    /// Searches across local SQLite tracks, indexed network source entries, saved & remote radio,
    /// subscribed podcast episodes, and active plugin media providers concurrently/cleanly.
    pub async fn search_unified(
        &self,
        opts: &UnifiedSearchOptions,
    ) -> CoreResult<UnifiedSearchResults> {
        let q_trim = opts.query.trim().to_string();
        if q_trim.is_empty() {
            return Ok(UnifiedSearchResults {
                query: String::new(),
                ..Default::default()
            });
        }
        let q_lower = q_trim.to_lowercase();

        // 1. Local SQLite FTS5 / covering snapshot search (offloaded via spawn_blocking if needed).
        let db = self.app.db().clone();
        let q_local = q_trim.clone();
        let local_limit = opts.local_limit.clamp(1, 500);
        let local_tracks = tokio::task::spawn_blocking(move || -> CoreResult<Vec<TrackRecord>> {
            let lq = LibraryQuery {
                search: Some(q_local),
                direction: SortDirection::Asc,
                ..Default::default()
            };
            let snap = query_window_snapshot(&db, &lq)?;
            let page = LibraryPagedReader::default().hydrate_window(&db, &snap, 0, local_limit)?;
            Ok(page.items)
        })
        .await
        .map_err(|e| CoreError::Conflict(format!("local search task join failed: {e}")))??;

        // 2. Indexed Network Sources search + warm lookup cache.
        let network_entries = self
            .network_sources
            .search_library(None, &q_trim, opts.network_limit.max(1))
            .await?;
        self.cache_network_entries(&network_entries);

        // 3. Saved Radio Stations + optional remote RadioBrowser mirrors.
        let saved_stations = self.radio.list_stations().await?;
        let saved_radio_stations: Vec<RadioStation> = saved_stations
            .into_iter()
            .filter(|st| {
                st.name.to_lowercase().contains(&q_lower)
                    || st
                        .country
                        .as_deref()
                        .is_some_and(|c| c.to_lowercase().contains(&q_lower))
                    || st.tags.iter().any(|t| t.to_lowercase().contains(&q_lower))
            })
            .take(opts.radio_limit.max(1))
            .collect();

        let remote_radio_stations = if opts.include_radio_browser {
            self.radio_browser
                .search(&q_trim, opts.radio_limit.clamp(1, 50), 0)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        // 4. Podcast Subscriptions episode filter.
        let subscriptions = self.podcasts.list_subscriptions().await?;
        let mut podcast_episodes = Vec::new();
        for sub in subscriptions {
            for ep in sub.episodes {
                if podcast_episodes.len() >= opts.podcast_limit.max(1) {
                    break;
                }
                let matches = ep.title.to_lowercase().contains(&q_lower)
                    || sub.title.to_lowercase().contains(&q_lower)
                    || ep
                        .description
                        .as_deref()
                        .is_some_and(|d| d.to_lowercase().contains(&q_lower));
                if matches {
                    podcast_episodes.push(UnifiedPodcastSearchHit {
                        subscription_id: sub.id.clone(),
                        subscription_title: sub.title.clone(),
                        episode: ep,
                    });
                }
            }
            if podcast_episodes.len() >= opts.podcast_limit.max(1) {
                break;
            }
        }

        // 5. Enabled Plugin Media Providers supporting Search.
        let mut provider_hits = Vec::new();
        let providers = self.plugin_manager.list_registered_providers().await;
        for reg in providers {
            if let Some(ref filter_ids) = opts.provider_ids
                && !filter_ids
                    .iter()
                    .any(|id| id == &reg.id || id == &reg.plugin_id)
            {
                continue;
            }
            if !reg
                .capabilities
                .contains(&TwilightMediaProviderCapability::Search)
                && !reg
                    .supported_methods
                    .iter()
                    .any(|m| m == "searchSongs" || m == "search")
            {
                continue;
            }
            let method = if reg.supported_methods.iter().any(|m| m == "searchSongs") {
                "searchSongs"
            } else {
                "search"
            };
            match self
                .plugin_manager
                .invoke_provider(
                    &reg.plugin_id,
                    &reg.id,
                    method,
                    &[
                        json!(q_trim),
                        json!(opts.provider_limit.clamp(1, 100)),
                        json!(0),
                    ],
                    None,
                )
                .await
            {
                Ok(val) => {
                    let items = val
                        .get("items")
                        .and_then(Value::as_array)
                        .cloned()
                        .or_else(|| val.as_array().cloned())
                        .unwrap_or_default();
                    let total = val
                        .get("total")
                        .and_then(Value::as_u64)
                        .map(|n| n as usize)
                        .unwrap_or(items.len());
                    provider_hits.push(UnifiedProviderSearchHit {
                        plugin_id: reg.plugin_id,
                        provider_id: reg.id,
                        items,
                        total,
                    });
                }
                Err(err) => {
                    warn!(
                        "provider search failed for `{}` ({}): {err}",
                        reg.id, reg.plugin_id
                    );
                }
            }
        }

        Ok(UnifiedSearchResults {
            query: q_trim,
            local_tracks,
            network_entries,
            saved_radio_stations,
            remote_radio_stations,
            podcast_episodes,
            provider_hits,
        })
    }

    // =========================================================================
    // 3. Plugin, NCM Gateway, Lyrics Fallback [2], Scrobble & Experience Host
    // =========================================================================

    /// Lists all discovered plugins and their runtime status descriptors.
    pub async fn list_plugins(&self) -> Vec<TwilightPluginDescriptor> {
        self.plugin_manager.list_descriptors().await
    }

    /// Persists enable/disable state for `plugin_id` in `plugin-states.json` and refreshes plugin discovery.
    pub async fn set_plugin_enabled(&self, plugin_id: &str, enabled: bool) -> CoreResult<()> {
        let descriptors = self.plugin_manager.list_descriptors().await;
        let desc = descriptors
            .iter()
            .find(|d| d.manifest.id == plugin_id)
            .ok_or_else(|| {
                CoreError::Plugin(PluginError::NotFound(format!(
                    "plugin `{plugin_id}` is not installed"
                )))
            })?;

        let state_path = self
            .config
            .plugin_data_root
            .clone()
            .unwrap_or_else(|| self.config.paths.data_dir.join("plugin-data"))
            .join("plugin-states.json");
        let persistence = PluginStatePersistence::new(&state_path);
        let mut states = persistence.load()?;

        let source = match desc.source.as_str() {
            "bundled" => TwilightPluginSource::Bundled,
            "tep" => TwilightPluginSource::Tep,
            "index" => TwilightPluginSource::Index,
            _ => TwilightPluginSource::Directory,
        };
        let now_str = now_epoch_ms().to_string();
        let entry =
            states
                .entry(plugin_id.to_string())
                .or_insert_with(|| TwilightPluginStateRecord {
                    enabled,
                    installed_at: desc.installed_at.clone().unwrap_or_else(|| now_str.clone()),
                    updated_at: now_str.clone(),
                    source,
                    active_version: Some(desc.manifest.version.clone()),
                    last_error: desc.error.clone(),
                    native_dsp_parameters: None,
                });
        entry.enabled = enabled;
        entry.updated_at = now_str;
        persistence.save(&states)?;
        self.plugin_manager.discover_plugins().await?;
        Ok(())
    }

    /// Lists all registered `mediaProvider` instances from activated plugins.
    pub async fn list_providers(&self) -> Vec<TwilightMediaProviderRegistration> {
        self.plugin_manager.list_registered_providers().await
    }

    /// Starts NetEase Cloud Music QR login via the active `ncm-provider` plugin
    /// (falling back to direct [`PureRustNcmGateway`] `/login/qr/key` + `/login/qr/create` if inactive).
    pub async fn ncm_start_qr_login(&self) -> CoreResult<Value> {
        if let Ok(()) = self
            .plugin_manager
            .ensure_plugin_active(INTERNAL_NCM_PLUGIN_ID)
            .await
            && let Ok(res) = self
                .plugin_manager
                .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "getQrLogin", &[], None)
                .await
        {
            return Ok(res);
        }

        let key_resp = self.ncm_gateway.invoke("/login/qr/key", &json!({})).await?;
        let unikey = key_resp
            .body
            .get("unikey")
            .or_else(|| key_resp.body.pointer("/data/unikey"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if unikey.is_empty() {
            return Err(CoreError::Plugin(PluginError::Network(
                "NCM gateway did not return QR unikey".into(),
            )));
        }
        let img_resp = self
            .ncm_gateway
            .invoke("/login/qr/create", &json!({ "key": unikey, "qrimg": true }))
            .await?;
        Ok(json!({
            "key": unikey,
            "qrurl": img_resp.body.pointer("/data/qrurl").cloned().unwrap_or(Value::Null),
            "imageDataUrl": img_resp.body.pointer("/data/qrimg").cloned().unwrap_or(Value::Null),
        }))
    }

    /// Polls NetEase Cloud Music QR login status (`800` expired / `801` waiting / `802` scanned / `803` success).
    pub async fn ncm_check_qr_login(&self, key: &str) -> CoreResult<NcmGatewayResponse> {
        if let Ok(()) = self
            .plugin_manager
            .ensure_plugin_active(INTERNAL_NCM_PLUGIN_ID)
            .await
            && let Ok(body) = self
                .plugin_manager
                .invoke_provider(
                    INTERNAL_NCM_PLUGIN_ID,
                    "ncm",
                    "checkQrLogin",
                    &[json!(key)],
                    None,
                )
                .await
        {
            return Ok(NcmGatewayResponse {
                status: 200,
                body,
                cookie: Vec::new(),
            });
        }

        Ok(self
            .ncm_gateway
            .invoke("/login/qr/check", &json!({ "key": key }))
            .await?)
    }

    /// Resolves a playable URL from a plugin `mediaProvider` (`getPlaybackUrl`), updating the
    /// plugin idle hibernation playback guard cleanly.
    pub async fn resolve_provider_playback_url(
        &self,
        plugin_id: &str,
        provider_id: &str,
        track_dto: &Value,
        quality: Option<NcmPlaybackQuality>,
    ) -> CoreResult<Value> {
        let tier = quality.unwrap_or_else(|| self.app.settings().snapshot().ncm_playback_quality);
        let q_str = ncm_quality_str(tier);
        let res = self
            .plugin_manager
            .invoke_provider(
                plugin_id,
                provider_id,
                "getPlaybackUrl",
                &[
                    track_dto.clone(),
                    json!({ "quality": q_str, "_twilightSourceIdentity": true }),
                ],
                None,
            )
            .await?;
        let active_url = res
            .get("streamUrl")
            .or_else(|| res.get("url"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        self.plugin_manager
            .set_active_playback_url(active_url)
            .await;
        Ok(res)
    }

    /// Resolves multi-layer lyrics adhering strictly to Twilight Echo's cascade:
    /// `[0] manual > [1] local sidecar/embedded & AMLL > [2] provider/online fallback`.
    ///
    /// When `force_provider_lookup` is `false`, provider lookup (`getLyrics`) is only invoked if
    /// `[0]` manual and `[1]` local/AMLL sources produced no original lyrics yet.
    pub async fn resolve_track_lyrics_with_providers(
        &self,
        mut req: TrackLyricsRequest,
        provider_hint: Option<(&str, &str, Value)>,
        force_provider_lookup: bool,
    ) -> ResolvedTrackLyricsSession {
        let initial = self.app.lyrics().resolve_track_lyrics(&req);
        if !force_provider_lookup && initial.original_source.is_some() {
            return initial;
        }

        if let Some((plugin_id, provider_id, track_dto)) = provider_hint
            && req.provider_lyrics.is_none()
        {
            match self
                .plugin_manager
                .invoke_provider(plugin_id, provider_id, "getLyrics", &[track_dto], None)
                .await
            {
                Ok(val) => {
                    if let Some(lrc) = non_empty_str(&val["lyrics"]) {
                        req.provider_lyrics = Some(lrc);
                    }
                    if let Some(word) = non_empty_str(&val["wordLyrics"]) {
                        req.provider_word_lyrics = Some(word);
                    }
                    if let Some(trans) = non_empty_str(&val["translatedLyrics"]) {
                        req.provider_translation = Some(trans);
                    }
                }
                Err(err) => {
                    warn!(
                        "provider lyrics fallback failed for `{plugin_id}`/`{provider_id}`: {err}"
                    );
                }
            }
        }

        self.app.lyrics().resolve_track_lyrics(&req)
    }

    /// Submits an NCM scrobble through [`CoreNcmListeningSync`] (`>= 10s` guard + duplicate session guard),
    /// respecting `settings.ncm_listening_sync_enabled`.
    pub async fn report_ncm_listening(
        &self,
        input: NcmListeningReportInput,
        account_id: i64,
        track_name: &str,
        artist_name: &str,
        level: Option<&str>,
    ) -> CoreResult<NcmListeningReportOutcome> {
        if !self.app.settings().snapshot().ncm_listening_sync_enabled {
            return Ok(NcmListeningReportOutcome {
                accepted: false,
                reason: "ncmListeningSyncEnabled is false".into(),
                upstream_response: None,
            });
        }

        let numeric_song_id = input
            .track_id
            .trim()
            .trim_start_matches("ncm:")
            .parse::<i64>()
            .map_err(|_| {
                CoreError::InvalidArgument(format!(
                    "track_id `{}` is not a valid numeric NCM song id",
                    input.track_id
                ))
            })?;

        let pm = Arc::clone(&self.plugin_manager);
        let name_owned = track_name.to_string();
        let artist_owned = artist_name.to_string();
        let level_owned = level.map(ToString::to_string);
        let dispatcher: ReportListeningFn = Arc::new(move |rep: NcmListeningReportInput| {
            let pm = Arc::clone(&pm);
            let name = name_owned.clone();
            let artist = artist_owned.clone();
            let lvl = level_owned.clone();
            Box::pin(async move {
                let mut payload = json!({
                    "id": numeric_song_id,
                    "accountId": account_id,
                    "time": rep.played_seconds,
                    "total": rep.duration_seconds,
                    "name": name,
                    "artist": artist,
                    "sourceid": rep.source_id,
                    "type": rep.source_type,
                });
                if let Some(br) = rep.bitrate {
                    payload["bitrate"] = json!(br);
                }
                if let Some(lv) = lvl {
                    payload["level"] = json!(lv);
                }
                pm.invoke_provider(
                    INTERNAL_NCM_PLUGIN_ID,
                    "ncm",
                    "reportListening",
                    &[payload],
                    Some(&rep.session_key),
                )
                .await
            })
        });

        Ok(self
            .ncm_listening_sync
            .submit_if_eligible(input, &dispatcher)
            .await?)
    }

    /// Launches/reuses an interactive [`SandboxedPluginInstance`] for declarative GPUI experiences
    /// and invokes its `onExperienceAction` callback.
    pub async fn dispatch_experience_action(
        &self,
        plugin_id: &str,
        event: &ExperienceActionEvent,
    ) -> CoreResult<Value> {
        let inst = self
            .ensure_interactive_experience_instance(plugin_id)
            .await?;
        Ok(inst.dispatch_experience_action(event).await?)
    }

    /// Invokes a command registered by `plugin_id` (`context.twilight.commands.register`).
    pub async fn invoke_plugin_command(
        &self,
        plugin_id: &str,
        command_id: &str,
        args: &[Value],
    ) -> CoreResult<Value> {
        let inst = self
            .ensure_interactive_experience_instance(plugin_id)
            .await?;
        Ok(inst.invoke_command(command_id, args).await?)
    }

    async fn ensure_interactive_experience_instance(
        &self,
        plugin_id: &str,
    ) -> CoreResult<Arc<SandboxedPluginInstance>> {
        if let Some(existing) = self
            .experience_host
            .interactive_instances
            .lock()
            .await
            .get(plugin_id)
            .cloned()
        {
            return Ok(existing);
        }

        let descriptors = self.plugin_manager.list_descriptors().await;
        let desc = descriptors
            .into_iter()
            .find(|d| d.manifest.id == plugin_id)
            .ok_or_else(|| {
                CoreError::Plugin(PluginError::NotFound(format!(
                    "plugin `{plugin_id}` is not installed"
                )))
            })?;
        if !desc.enabled && desc.status == TwilightPluginStatus::Disabled {
            return Err(CoreError::Plugin(PluginError::InvalidInput(format!(
                "plugin `{plugin_id}` is disabled"
            ))));
        }

        let host_services: Arc<dyn HostServices> = Arc::new(TwilightRuntimeHostServices {
            app: Arc::clone(&self.app),
            experience_host: Arc::clone(&self.experience_host),
        });
        let launch_cfg = SandboxLaunchConfig {
            manifest: desc.manifest,
            plugin_root: desc.paths.root,
            data_dir: desc.paths.data_dir,
            settings_repo: self.plugin_manager.settings_repository().clone(),
            http: self.http.clone(),
            ncm_gateway: Some(self.ncm_gateway.clone()),
            official_ncm_login_available: self.config.official_ncm_login_available,
            qishui_auth: self.qishui_auth.clone(),
            host_services,
            allow_loopback_http: self.config.allow_loopback_http,
            memory_limit_bytes: DEFAULT_JS_MEMORY_LIMIT_BYTES,
            max_stack_size_bytes: DEFAULT_JS_STACK_SIZE_BYTES,
            activation_timeout: std::time::Duration::from_millis(DEFAULT_ACTIVATION_TIMEOUT_MS),
            rpc_timeout: std::time::Duration::from_millis(DEFAULT_RPC_TIMEOUT_MS),
        };
        let inst = Arc::new(SandboxedPluginInstance::start_and_activate(launch_cfg).await?);
        self.experience_host
            .interactive_instances
            .lock()
            .await
            .insert(plugin_id.to_string(), Arc::clone(&inst));
        Ok(inst)
    }

    // =========================================================================
    // 4. Bridge, SyncGroup, DLNA/Chromecast Cast & LAN Remote Control
    // =========================================================================

    /// Switches active audio zone back to local output (disconnecting Bridge/SyncGroup/Cast transports).
    pub async fn switch_to_local_zone(
        &self,
        output_config: Option<OutputConfig>,
    ) -> CoreResult<ActiveAudioZone> {
        self.zones.release_remote_zone_transports().await;
        if let Some(cfg) = output_config
            && self.app.playback().native().is_some()
        {
            self.app.playback().apply_output_config(cfg)?;
        }
        let zone = ActiveAudioZone::Local;
        *self.zones.active_zone.write() = zone.clone();
        self.refresh_remote_snapshot().await;
        Ok(zone)
    }

    /// Switches active zone to an encrypted `twilight-bridge://` receiver endpoint.
    pub async fn switch_to_bridge_zone(
        &self,
        uri_str: &str,
        sample_rate: u32,
        channels: u32,
    ) -> CoreResult<ActiveAudioZone> {
        let uri = BridgeUri::parse(uri_str)?;
        self.zones.release_remote_zone_transports().await;
        let sender = BridgeSender::connect(&uri, "twilight-echo-core").await?;
        let facts = sender.facts();
        let peer_name = sender.peer_name().to_string();
        let format = twilight_bridge::BridgeAudioFormat::new(
            sample_rate.max(44_100),
            channels.max(2),
            twilight_bridge::wire::BridgeWireFormat::Float32Le,
            0,
        )?;
        let capture_device = bridge_capture_device(&format);
        *self.zones.bridge_sender.lock().await = Some(sender);

        let zone = ActiveAudioZone::Bridge {
            uri: uri.to_uri_string(),
            device_name: if !facts.device_name.is_empty() {
                Some(facts.device_name)
            } else {
                Some(peer_name)
            },
            capture_device,
            sample_rate: format.sample_rate,
            channels: format.channels,
        };
        *self.zones.active_zone.write() = zone.clone();
        self.refresh_remote_snapshot().await;
        Ok(zone)
    }

    /// Executes an atomic [`BridgeSender`] clock ping if a Bridge zone is active.
    pub async fn ping_active_bridge_clock(
        &self,
    ) -> CoreResult<Option<twilight_bridge::BridgeClockSample>> {
        let guard = self.zones.bridge_sender.lock().await;
        let Some(ref sender) = *guard else {
            return Ok(None);
        };
        Ok(Some(sender.ping_clock().await?))
    }

    /// Starts coordinated multi-room playback on a configured [`SyncGroupDescriptor`].
    pub async fn switch_to_sync_group(
        &self,
        group_id: &str,
        outputs: Vec<Arc<dyn SyncGroupMemberOutput>>,
        sample_rate: u32,
        media_frame: u64,
    ) -> CoreResult<SyncGroupEngineState> {
        let desc = self
            .zones
            .list_sync_groups()
            .into_iter()
            .find(|g| g.id == group_id)
            .ok_or_else(|| CoreError::NotFound(format!("sync group `{group_id}` not found")))?;

        self.zones.release_remote_zone_transports().await;
        let mut engine = SyncGroupEngine::new(outputs, sample_rate)?;
        let state = engine.start_coordinated(media_frame).await?.clone();
        *self.zones.sync_group.lock().await = Some(ActiveSyncGroupSession {
            group_id: desc.id.clone(),
            group_name: desc.name.clone(),
            engine,
        });
        *self.zones.active_zone.write() = ActiveAudioZone::SyncGroup {
            group_id: desc.id,
            group_name: desc.name,
        };
        self.refresh_remote_snapshot().await;
        Ok(state)
    }

    /// Advances steady-state PI drift correction on the active [`SyncGroupEngine`], if running.
    pub async fn tick_active_sync_group(
        &self,
        now_ms: f64,
    ) -> CoreResult<Option<SyncGroupEngineState>> {
        let mut guard = self.zones.sync_group.lock().await;
        let Some(ref mut session) = *guard else {
            return Ok(None);
        };
        Ok(Some(session.engine.tick(now_ms).await?.clone()))
    }

    /// Returns `(group_id, group_name, engine_state)` for the active Sync Group session, if any.
    pub async fn active_sync_group_snapshot(
        &self,
    ) -> Option<(String, String, SyncGroupEngineState)> {
        let guard = self.zones.sync_group.lock().await;
        guard.as_ref().map(|s| {
            (
                s.group_id.clone(),
                s.group_name.clone(),
                s.engine.state().clone(),
            )
        })
    }

    /// Pauses the active Sync Group session without clearing persisted catalog entries.
    pub async fn pause_active_sync_group(&self) -> CoreResult<()> {
        let mut guard = self.zones.sync_group.lock().await;
        if let Some(ref mut session) = *guard {
            session.engine.pause().await?;
        }
        Ok(())
    }

    /// Casts a media URL to a discovered UPnP/DLNA renderer and switches the active zone to `Dlna`.
    pub async fn cast_to_dlna(
        &self,
        device: CastDeviceInfo,
        media_url: &str,
        title: &str,
        artist: Option<&str>,
        album: Option<&str>,
        content_type: Option<&str>,
    ) -> CoreResult<ActiveAudioZone> {
        self.zones.release_remote_zone_transports().await;
        self.zones
            .dlna
            .load_and_play(&device, media_url, title, artist, album, content_type)
            .await?;
        let zone = ActiveAudioZone::Dlna { device };
        *self.zones.active_zone.write() = zone.clone();
        self.refresh_remote_snapshot().await;
        Ok(zone)
    }

    /// Connects to a Chromecast TLS receiver, loads media into the Default Media Receiver,
    /// and switches the active zone to `Chromecast`.
    pub async fn cast_to_chromecast(
        &self,
        host: &str,
        port: u16,
        name: &str,
        usn: Option<String>,
        content_id: &str,
        content_type: &str,
        title: &str,
        artist: &str,
        album: &str,
    ) -> CoreResult<ActiveAudioZone> {
        self.zones.release_remote_zone_transports().await;
        let client = ChromecastClient::connect(host, port).await?;
        client
            .load_media(content_id, content_type, title, artist, album)
            .await?;
        *self.zones.chromecast.lock().await = Some(client);
        let zone = ActiveAudioZone::Chromecast {
            name: name.to_string(),
            host: host.to_string(),
            port,
            usn,
        };
        *self.zones.active_zone.write() = zone.clone();
        self.refresh_remote_snapshot().await;
        Ok(zone)
    }

    /// Starts the embedded [`RemoteHttpServer`] wired directly to playback commands, SQLite browse,
    /// core RPC dispatch, and SSE state snapshots.
    pub async fn start_remote_server(
        self: &Arc<Self>,
        mut config: RemoteHttpServerConfig,
    ) -> CoreResult<SocketAddr> {
        if config.server_name.trim().is_empty() {
            config.server_name = self.config.remote_server_name.clone();
        }
        if config.trust_store_path.is_none() {
            config.trust_store_path = self.config.remote_trust_store_path.clone().or_else(|| {
                Some(
                    self.config
                        .paths
                        .data_dir
                        .join("remote-trusted-devices.json"),
                )
            });
        }
        if config.static_root.is_none() {
            config.static_root = self.config.remote_static_root.clone();
        }

        let server = RemoteHttpServer::start(config).await?;
        let local_addr = server.local_addr();

        let rt_cmd = Arc::clone(self);
        server.set_command_handler(Arc::new(move |cmd| {
            let rt = Arc::clone(&rt_cmd);
            Box::pin(async move {
                rt.execute_remote_command(cmd)
                    .await
                    .map_err(core_to_bridge_error)
            })
        }));

        let rt_browse = Arc::clone(self);
        server.set_browse_handler(Arc::new(move |req| {
            let rt = Arc::clone(&rt_browse);
            Box::pin(async move { rt.handle_remote_browse(req).map_err(core_to_bridge_error) })
        }));

        let rt_rpc = Arc::clone(self);
        let rpc_handler: RemoteCoreRpcHandler = Arc::new(move |body, _token, _trusted| {
            let rt = Arc::clone(&rt_rpc);
            Box::pin(async move {
                rt.handle_remote_core_rpc(body)
                    .await
                    .map_err(core_to_bridge_error)
            })
        });
        server.set_core_rpc_handler(rpc_handler);

        {
            let mut slot = self.zones.remote_server.lock().await;
            if let Some(mut old) = slot.take() {
                old.shutdown().await;
            }
            *slot = Some(server);
        }
        self.refresh_remote_snapshot().await;
        Ok(local_addr)
    }

    /// Executes a [`PlayerRemoteCommand`] across [`PlaybackCoordinator`] + active Cast zone.
    pub async fn execute_remote_command(&self, cmd: PlayerRemoteCommand) -> CoreResult<()> {
        match cmd {
            PlayerRemoteCommand::PlayPause => {
                let is_playing =
                    self.app.playback().snapshot().clock.state == PlaybackTransportState::Playing;
                if is_playing {
                    self.app.playback().pause()?;
                } else {
                    self.app.playback().play()?;
                }
            }
            PlayerRemoteCommand::Play => {
                self.app.playback().play()?;
                if let ActiveAudioZone::Dlna { ref device } = self.zones.active_zone() {
                    let _ = self.zones.dlna.play(device).await;
                } else if let Some(ref cast) = *self.zones.chromecast.lock().await {
                    let _ = cast.play().await;
                }
            }
            PlayerRemoteCommand::Pause => {
                self.app.playback().pause()?;
                if let ActiveAudioZone::Dlna { ref device } = self.zones.active_zone() {
                    let _ = self.zones.dlna.pause(device).await;
                } else if let Some(ref cast) = *self.zones.chromecast.lock().await {
                    let _ = cast.pause().await;
                }
            }
            PlayerRemoteCommand::Previous => {
                self.app.playback().previous(true)?;
            }
            PlayerRemoteCommand::Next => {
                self.app.playback().next(true)?;
            }
            PlayerRemoteCommand::Seek { position_seconds } => {
                self.app.playback().seek(position_seconds)?;
                if let ActiveAudioZone::Dlna { ref device } = self.zones.active_zone() {
                    let _ = self.zones.dlna.seek(device, position_seconds).await;
                } else if let Some(ref cast) = *self.zones.chromecast.lock().await {
                    let _ = cast.seek(position_seconds).await;
                }
            }
            PlayerRemoteCommand::SetVolume { volume } => {
                let applied = self.app.playback().set_volume(volume)?;
                if let ActiveAudioZone::Dlna { ref device } = self.zones.active_zone() {
                    let _ = self.zones.dlna.set_volume(device, applied).await;
                } else if let Some(ref cast) = *self.zones.chromecast.lock().await {
                    let _ = cast.set_volume(applied).await;
                }
            }
            PlayerRemoteCommand::JumpQueue { index, revision } => {
                self.app
                    .playback()
                    .jump_to_queue_index(index, Some(revision as i64), true)?;
            }
            PlayerRemoteCommand::RemoveQueue { index, revision } => {
                self.app
                    .playback()
                    .remove_queue_index(index, Some(revision as i64))?;
            }
            PlayerRemoteCommand::PlayTrack { id } => {
                let _ = get_track_by_id(self.app.db(), &id)?
                    .ok_or_else(|| CoreError::NotFound(format!("track `{id}` not found")))?;
                let mode = self.app.playback().snapshot().play_mode;
                self.app.playback().load_tracks(
                    &[QueueInsertItem {
                        track_id: id,
                        snapshot_json: None,
                    }],
                    0,
                    mode,
                    "remote",
                    true,
                )?;
            }
            PlayerRemoteCommand::EnqueueTrack { id } => {
                let _ = get_track_by_id(self.app.db(), &id)?
                    .ok_or_else(|| CoreError::NotFound(format!("track `{id}` not found")))?;
                self.app.playback().enqueue_items(
                    &[QueueInsertItem {
                        track_id: id,
                        snapshot_json: None,
                    }],
                    false,
                )?;
            }
            PlayerRemoteCommand::SetPlayMode { mode } => {
                let parsed = parse_play_mode_wire(&mode)?;
                self.app.playback().set_play_mode(parsed)?;
            }
        }
        self.refresh_remote_snapshot().await;
        Ok(())
    }

    /// Pushes current playback + active zone state to connected LAN Remote SSE subscribers.
    pub async fn refresh_remote_snapshot(&self) {
        let mut snap = build_player_state_json(&self.app.playback().snapshot());
        snap["activeZone"] = json!(self.zones.active_zone());
        if let Some(ref srv) = *self.zones.remote_server.lock().await {
            srv.update_snapshot(snap);
        }
    }

    fn handle_remote_browse(&self, req: RemoteBrowseRequest) -> CoreResult<Value> {
        let limit = req.limit.clamp(1, 500);
        let search = (!req.query.trim().is_empty()).then(|| req.query.trim().to_string());
        let db = self.app.db();
        match req.view {
            RemoteBrowseView::Library => {
                let q = LibraryQuery {
                    search,
                    direction: SortDirection::Asc,
                    ..Default::default()
                };
                let snap = query_window_snapshot(db, &q)?;
                let page =
                    LibraryPagedReader::default().hydrate_window(db, &snap, req.offset, limit)?;
                Ok(json!({
                    "offset": page.offset,
                    "total": page.total,
                    "libraryRevision": page.library_revision,
                    "items": page.items,
                }))
            }
            RemoteBrowseView::Playlists => {
                if let Some(pid) = req
                    .playlist_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let items = get_playlist_items(db, pid)?;
                    let total = items.len();
                    let start = req.offset.min(total);
                    let end = (start + limit).min(total);
                    Ok(json!({
                        "offset": start,
                        "total": total,
                        "playlistId": pid,
                        "items": items[start..end],
                    }))
                } else {
                    let mut pls = list_playlists(db)?;
                    if let Some(ref s) = search {
                        let lower = s.to_lowercase();
                        pls.retain(|p| p.name.to_lowercase().contains(&lower));
                    }
                    let total = pls.len();
                    let start = req.offset.min(total);
                    let end = (start + limit).min(total);
                    Ok(json!({
                        "offset": start,
                        "total": total,
                        "items": pls[start..end],
                    }))
                }
            }
            RemoteBrowseView::Queue => {
                let Some(win) = self.app.playback().snapshot().window else {
                    return Ok(json!({
                        "offset": 0,
                        "total": 0,
                        "revision": 0,
                        "items": [],
                    }));
                };
                let page = read_queue_page(db, &win.queue.id, req.offset, limit)?;
                Ok(json!({
                    "offset": page.offset,
                    "total": page.queue.total,
                    "revision": page.queue.revision,
                    "index": page.queue.index,
                    "items": page.items,
                }))
            }
        }
    }

    async fn handle_remote_core_rpc(&self, body: Value) -> CoreResult<Value> {
        let method = body
            .get("name")
            .or_else(|| body.get("method"))
            .or_else(|| body.get("action"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let params = body
            .get("params")
            .cloned()
            .or_else(|| {
                body.get("args")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first().cloned())
            })
            .unwrap_or(Value::Null);
        match method {
            "player.getState" => Ok(build_player_state_json(&self.app.playback().snapshot())),
            "player.play" => {
                self.execute_remote_command(PlayerRemoteCommand::Play)
                    .await?;
                Ok(json!({ "ok": true }))
            }
            "player.pause" => {
                self.execute_remote_command(PlayerRemoteCommand::Pause)
                    .await?;
                Ok(json!({ "ok": true }))
            }
            "player.next" => {
                self.execute_remote_command(PlayerRemoteCommand::Next)
                    .await?;
                Ok(json!({ "ok": true }))
            }
            "player.previous" => {
                self.execute_remote_command(PlayerRemoteCommand::Previous)
                    .await?;
                Ok(json!({ "ok": true }))
            }
            "player.seek" => {
                let sec = params
                    .get("positionSeconds")
                    .or_else(|| body.get("positionSeconds"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                self.execute_remote_command(PlayerRemoteCommand::Seek {
                    position_seconds: sec,
                })
                .await?;
                Ok(json!({ "ok": true }))
            }
            "zones.getActive" => Ok(serde_json::to_value(self.zones.active_zone())?),
            "zones.listSyncGroups" => Ok(serde_json::to_value(self.zones.list_sync_groups())?),
            "plugins.list" => Ok(serde_json::to_value(self.list_plugins().await)?),
            "library.search" => {
                let query = params
                    .get("query")
                    .or_else(|| body.get("query"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let limit = params
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(50)
                    .clamp(1, 200) as usize;
                let res = self
                    .search_unified(&UnifiedSearchOptions {
                        query,
                        local_limit: limit,
                        network_limit: limit,
                        radio_limit: 20,
                        podcast_limit: 20,
                        provider_limit: 20,
                        include_radio_browser: false,
                        provider_ids: None,
                    })
                    .await?;
                Ok(serde_json::to_value(res)?)
            }
            other => Err(CoreError::NotFound(format!(
                "unsupported core RPC method `{other}`"
            ))),
        }
    }

    /// Approves or denies a pending LAN Remote device pairing request.
    pub async fn decide_remote_pairing(&self, request_id: &str, allow: bool) -> bool {
        if let Some(ref srv) = *self.zones.remote_server.lock().await {
            srv.decide_pairing(request_id, allow)
        } else {
            false
        }
    }

    /// Gracefully stops Bridge/Cast/SyncGroup zones, LAN Remote server, QuickJS plugins,
    /// custom `tae::InputProvider`, and flushes [`AppCore`] persistence.
    pub async fn shutdown_async(&self) -> CoreResult<()> {
        if let Some(mut srv) = self.zones.remote_server.lock().await.take() {
            srv.shutdown().await;
        }
        self.zones.release_remote_zone_transports().await;
        self.experience_host.shutdown_interactive_sessions().await;
        self.plugin_manager.shutdown_all().await;
        let _ = self.app.playback().set_input_provider(None);
        self.app.shutdown()?;
        Ok(())
    }
}

fn network_entry_cache_key(profile_id: &str, entry_id: &str) -> String {
    format!("{profile_id}\0{entry_id}")
}

fn resolve_default_bundled_plugins_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("resources").join("plugins"));
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/plugins"));
    candidates.push(PathBuf::from("resources/plugins"));
    candidates.into_iter().find(|p| p.is_dir())
}

fn build_proxy_config(settings: &AppSettings) -> PluginProxyConfig {
    let custom_url = {
        let host = settings.proxy_host.trim();
        if !host.is_empty() && settings.proxy_port > 0 {
            if host.contains("://") {
                Some(format!("{host}:{}", settings.proxy_port))
            } else {
                Some(format!("http://{host}:{}", settings.proxy_port))
            }
        } else {
            None
        }
    };
    PluginProxyConfig {
        mode: match settings.proxy_mode {
            ProxyMode::Auto => PluginProxyMode::Auto,
            ProxyMode::Custom => PluginProxyMode::Custom,
            ProxyMode::Off => PluginProxyMode::Off,
        },
        custom_url,
        ..Default::default()
    }
}

fn ncm_quality_str(q: NcmPlaybackQuality) -> &'static str {
    match q {
        NcmPlaybackQuality::Auto => "auto",
        NcmPlaybackQuality::Standard => "standard",
        NcmPlaybackQuality::Exhigh => "exhigh",
        NcmPlaybackQuality::Lossless => "lossless",
        NcmPlaybackQuality::Hires => "hires",
    }
}

fn non_empty_str(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn parse_play_mode_wire(raw: &str) -> CoreResult<PlaybackOrderMode> {
    match raw.trim() {
        "sequential" | "sequence" => Ok(PlaybackOrderMode::Sequential),
        "listLoop" | "loop" => Ok(PlaybackOrderMode::ListLoop),
        "repeat" | "repeatOne" => Ok(PlaybackOrderMode::Repeat),
        "shuffle" => Ok(PlaybackOrderMode::Shuffle),
        "heart" => Ok(PlaybackOrderMode::Heart),
        other => Err(CoreError::InvalidArgument(format!(
            "unsupported playMode `{other}`"
        ))),
    }
}

fn play_track_value_on_app(
    app: &AppCore,
    track_val: &Value,
) -> CoreResult<PlaybackCoordinatorState> {
    if let Some(id) = track_val
        .get("id")
        .or_else(|| track_val.get("trackId"))
        .and_then(Value::as_str)
    {
        if get_track_by_id(app.db(), id)?.is_some() {
            return app.playback().enqueue_items(
                &[QueueInsertItem {
                    track_id: id.to_string(),
                    snapshot_json: None,
                }],
                true,
            );
        }
        return app.playback().enqueue_items(
            &[QueueInsertItem {
                track_id: id.to_string(),
                snapshot_json: Some(track_val.to_string()),
            }],
            true,
        );
    }
    app.playback().play()
}

fn build_player_state_json(state: &PlaybackCoordinatorState) -> Value {
    let cur = state.window.as_ref().and_then(|w| w.current.as_ref());
    let (track_id, title, artist, album) = match cur {
        Some(entry) => {
            if let Some(ref tr) = entry.track {
                (
                    entry.track_id.clone(),
                    tr.title.clone(),
                    tr.artist.clone(),
                    tr.album.clone(),
                )
            } else if let Some(val) = entry
                .snapshot_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
            {
                (
                    entry.track_id.clone(),
                    val.get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    val.get("artist")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    val.get("album")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                )
            } else {
                (
                    entry.track_id.clone(),
                    String::new(),
                    String::new(),
                    String::new(),
                )
            }
        }
        None => (String::new(), String::new(), String::new(), String::new()),
    };

    let (queue_index, queue_length, queue_revision) = state
        .window
        .as_ref()
        .map(|w| (w.queue.index, w.queue.total, w.queue.revision))
        .unwrap_or((-1, 0, 0));

    let state_str = match state.clock.state {
        PlaybackTransportState::Playing => "playing",
        PlaybackTransportState::Paused => "paused",
        PlaybackTransportState::Loading => "loading",
        PlaybackTransportState::Stalled => "stalled",
        PlaybackTransportState::Ended | PlaybackTransportState::Idle => "stopped",
    };

    let play_mode_str = match state.play_mode {
        PlaybackOrderMode::Sequential => "sequence",
        PlaybackOrderMode::ListLoop => "listLoop",
        PlaybackOrderMode::Repeat => "repeat",
        PlaybackOrderMode::Shuffle => "shuffle",
        PlaybackOrderMode::Heart => "heart",
    };

    json!({
        "isPlaying": state.clock.state == PlaybackTransportState::Playing,
        "state": state_str,
        "trackId": track_id,
        "title": title,
        "artist": artist,
        "album": album,
        "position": state.clock.position,
        "duration": state.clock.duration,
        "volume": state.volume,
        "muted": false,
        "queueIndex": queue_index,
        "queueLength": queue_length,
        "queueRevision": queue_revision,
        "playMode": play_mode_str,
    })
}

fn core_to_bridge_error(err: CoreError) -> BridgeError {
    match err {
        CoreError::Bridge(b) => b,
        CoreError::InvalidArgument(m) => BridgeError::InvalidArgument(m),
        CoreError::NotFound(m) | CoreError::Conflict(m) => BridgeError::Protocol(m),
        other => BridgeError::Protocol(other.to_string()),
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
