//! Unified thread-safe [`TwilightRuntime`] hub integrating [`AppCore`]
//! (`twilight-db`, `twilight-media`, `twilight-theme`, `tae`) with:
//! - `twilight-network` (`NetworkSourcesManager`, `RadioService`, `RadioBrowserClient`,
//!   `PodcastService`, custom `tae::InputProvider` / `tae::SeekableInputStream`)
//! - `twilight-plugins` (`PluginManager`, `PureRustNcmGateway`, `CoreNcmListeningSync`,
//!   `NcmSongCache`, `CoreNcmCloudTransferService`, `HostServices`, `DeclarativeExperienceHost`)
//! - `twilight-bridge` (`BridgeSender`, `GroupCatalog`, `SyncGroupEngine`, `DlnaClient`,
//!   `ChromecastClient`, `RemoteHttpServer`)

#[path="playing_sources.rs"] mod playing_sources;
pub use playing_sources::OnlineLyricCandidate;
#[path="current_favorite.rs"] mod current_favorite;
#[path = "podcast_progress.rs"] pub(crate) mod podcast_progress;
/// Page actions mirror the source's distinct track snapshots and queue behavior.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum NetworkPageTransport { PlayEntry, EnqueueEntry, PlayDirectory }

#[path="cover_art.rs"] mod cover_art;
pub use cover_art::{ArtworkBroker,ArtworkSize};
#[path="provider_audio.rs"] pub(crate) mod provider_audio;
#[path="streaming_discovery.rs"] mod streaming_discovery;
pub use streaming_discovery::{DiscoveryKind,DiscoveryContext,DiscoveryListing,HomeFeed,DashboardFeed};
#[path="cloud_drive.rs"] pub mod cloud_drive;
#[path="provider_library.rs"] mod provider_library;
pub use provider_library::{ProviderLibrary,NcmShelf,NcmSongs,RecentViewOptions};
#[path="desktop_output_bridge.rs"] pub mod desktop_bridge;
#[path="provider_browse.rs"] mod provider_browse;
pub use provider_browse::{ProviderBrowse,ProviderBrowseWindow,ProviderBrowseRows,BrowseCommand,BrowseSelection,BrowseMenuInfo,BrowseReceipt};
#[path="provider_downloads.rs"] pub mod provider_downloads;
#[path="hub_zones.rs"] pub mod hub_zones;
#[path="cast_media.rs"] mod cast_media;
#[path="cast_transport.rs"] pub(crate) mod cast_transport;
pub use cast_transport::Command as CastTransportCommand;
pub use hub_zones::*;
#[path="hub_plugins.rs"] pub mod hub_plugins;
pub use hub_plugins::*;
#[path="remote_bridge.rs"] mod remote_bridge;
#[path="remote_catalog.rs"] mod remote_catalog;
pub use remote_bridge::{build_remote_qr_data_uri, build_remote_urls, resolve_default_remote_static_root};
pub use current_favorite::CurrentFavorite;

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
use tracing::warn;
use twilight_bridge::{
    BridgeError, BridgeSender, BridgeUri, CastDeviceInfo, ChromecastClient, DlnaClient,
    GroupCatalog, PlayerRemoteCommand, RemoteBrowseRequest, RemoteCoreRpcHandler,
    RemoteHttpServer, RemoteHttpServerConfig, SyncGroupDescriptor, SyncGroupEngine,
    SyncGroupEngineState, SyncGroupMemberOutput, bridge_capture_device,
};
use twilight_db::library::{
    LibraryPagedReader, LibraryQuery, SortDirection, TrackPatch, TrackRecord, get_track_by_id,
    patch_track, query_window_snapshot,
};
use twilight_db::personal::{
    append_tracks_to_manual_playlist, list_playlists, remove_tracks_from_manual_playlist,
    upsert_playlist,
};
use twilight_db::queue::QueueInsertItem;
use twilight_network::{
    AdapterRegistry, CredentialCodec, DefaultVaultCodec, NetworkByteStream, NetworkEntry,
    NetworkLibraryStore, NetworkPlaybackMode, NetworkPlaybackPlan, NetworkSourceSession,
    NetworkSourcesManager, PodcastEpisode, PodcastService, PodcastSubscription, RadioBrowserClient,
    RadioBrowserStation, RadioService, RadioStation,
};
use twilight_plugins::ncm::listening::ReportListeningFn;
use twilight_plugins::runtime::host_api::async_trait_shim::BoxFuture as PluginBoxFuture;
use twilight_plugins::types::TwilightMediaProviderCapability;
use twilight_plugins::{
    CoreNcmCloudTransferService, CoreNcmListeningSync, ExperienceActionEvent, ExperienceUiSchema,
    HostServices, INTERNAL_NCM_PLUGIN_ID, NcmGatewayConfig, NcmGatewayResponse,
    NcmListeningReportInput, NcmListeningReportOutcome, NcmSongCache, OverlayNotification,
    OverlayRuntimeState, PluginError, PluginIndexService, PluginManager, PluginManagerConfig,
    PluginStartupPlan, ProxyAwareHttpClient, ProxyConfig as PluginProxyConfig,
    ProxyMode as PluginProxyMode, PureRustNcmGateway, QishuiAuthBridge,
    TwilightMediaProviderRegistration, TwilightPluginDescriptor, TwilightPluginType,
    TwilightUiContribution, normalize_overlay_config,
};

use crate::analytics::{ResolvedTrackLyricsSession, TrackLyricsRequest};
use crate::app_core::{AppCore, AppCorePaths};
use crate::error::{CoreError, CoreResult};
use crate::playback::{PlaybackCoordinatorState, PlaybackTransportState};
use crate::settings::{AppSettings, NcmPlaybackQuality, PlaybackOrderMode, ProxyMode};

const MAX_EXPERIENCE_OVERLAY_NOTIFICATIONS: usize = 64;
const MAX_EXPERIENCE_HOST_EVENTS: usize = 256;
#[path = "artist_profile_runtime.rs"]
pub mod artist_profile;
#[path = "album_metadata_policy.rs"]
mod album_metadata_policy;
#[path = "release_playback.rs"]
mod release_playback;
#[path = "requested_metadata.rs"]
mod requested_metadata;
pub use release_playback::{ReleaseAttempt, ReleasePlayback};
#[path = "music_search.rs"]
mod music_search;
pub use music_search::{SearchProviderHealth, SongSearchPage, SongSearchRequest, SongSearchScope};
#[path = "collection_search.rs"]
mod collection_search;
pub use collection_search::{
    CollectionDetail, CollectionSearchPage, CollectionSearchRequest, CollectionSource,
    collection_key,
};
#[path = "rhine.rs"]
pub mod rhine;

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

/// A shell-owned, explicit sign-in dialog. Headless runtimes have no web authorization surface.
pub type OfficialSignIn = fn(tokio::sync::oneshot::Receiver<()>) -> std::pin::Pin<Box<dyn std::future::Future<Output=std::result::Result<String,String>> + Send>>;
/// Configuration for constructing or bootstrapping a [`TwilightRuntime`].
#[derive(Clone)]
pub struct TwilightRuntimeConfig {
    #[cfg(feature="provider-fixtures")] pub offline_bilibili_fixture:bool,
    #[cfg(feature="provider-fixtures")] pub offline_ncm_media: Option<PathBuf>,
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
    /// Matches the original host's opt-in for paired clients to manage plugin packages.
    pub remote_plugin_management: bool,
    pub headless: bool,
    /// Optional explicit output supplied by an embedding host. The desktop default uses the selected real DAC.
    pub zone_receiver_factory: Option<Arc<dyn Fn(twilight_bridge::BridgeAudioFormat)->twilight_bridge::BridgeResult<Arc<dyn twilight_bridge::BridgeReceiverSink>>+Send+Sync>>,
    pub desktop_remote_bind_ip: std::net::IpAddr,
    /// Whether official NetEase webpage fallback login is advertised inside `ncm-provider`.
    pub official_ncm_login_available: bool,
    pub official_sign_in: Option<OfficialSignIn>,
    /// Run incremental read-only legacy `%APPDATA%\TwilightEcho` sync on boot (default `true` for `new`, `false` for `isolated`).
    pub legacy_sync_on_boot: bool,
}

impl TwilightRuntimeConfig {
    /// Builds defaults for the supplied [`AppCorePaths`] and optional [`tae::Engine`].
    pub fn new(paths: AppCorePaths, native_engine: Option<Arc<Engine>>) -> Self {
        Self { 
            #[cfg(feature="provider-fixtures")] offline_bilibili_fixture:false,
            #[cfg(feature="provider-fixtures")] offline_ncm_media:None,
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
            remote_plugin_management: false,
            headless: false,
            zone_receiver_factory:None,
            desktop_remote_bind_ip: std::net::Ipv4Addr::UNSPECIFIED.into(),
            official_ncm_login_available: true,
            official_sign_in: None,
            legacy_sync_on_boot: true,
        }
    }

    /// Creates an isolated runtime config rooted under `root_dir` suitable for automated tests.
    pub fn isolated(root_dir: impl AsRef<Path>, native_engine: Option<Arc<Engine>>) -> Self {
        let mut cfg = Self::new(AppCorePaths::isolated(root_dir), native_engine);
        cfg.legacy_sync_on_boot = false;
        cfg.desktop_remote_bind_ip = std::net::Ipv4Addr::LOCALHOST.into();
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
/// and UI contribution registries for active plugins.
pub struct DeclarativeExperienceHost {
    schemas: SyncRwLock<BTreeMap<(String, String), StoredExperienceSchema>>,
    notifications: SyncMutex<VecDeque<RecordedOverlayNotification>>,
    events: SyncMutex<VecDeque<RecordedHostEvent>>,
    ui_contributions: SyncRwLock<BTreeMap<String, Vec<TwilightUiContribution>>>,
    // A hidden island releases the window owner but retains the last DIY configuration.
    overlay_state: SyncRwLock<(OverlayRuntimeState, Option<String>)>,
    clipboard_fallback: SyncMutex<String>,
    settings: std::sync::OnceLock<std::sync::Weak<crate::settings::SettingsStore>>,
}

impl Default for DeclarativeExperienceHost {
    fn default() -> Self {
        Self::new()
    }
}

impl DeclarativeExperienceHost {
    /// Attaches `SettingsStore` so error messages follow the active locale.
    pub fn attach_settings(&self, settings: &Arc<crate::settings::SettingsStore>) {
        let _ = self.settings.set(Arc::downgrade(settings));
    }

    fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }

    /// Creates an empty declarative experience host store.
    pub fn new() -> Self {
        Self {
            schemas: SyncRwLock::new(BTreeMap::new()),
            notifications: SyncMutex::new(VecDeque::new()),
            events: SyncMutex::new(VecDeque::new()),
            ui_contributions: SyncRwLock::new(BTreeMap::new()),
            overlay_state: SyncRwLock::new((OverlayRuntimeState {
                owner_plugin_id: None,
                visible: false,
                config: normalize_overlay_config(&json!({})),
            },None)),
            clipboard_fallback: SyncMutex::new(String::new()),
            settings: std::sync::OnceLock::new(),
        }
    }

    pub fn record_ui_contribution(&self, plugin_id: &str, contribution: TwilightUiContribution) {
        let mut map = self.ui_contributions.write();
        let list = map.entry(plugin_id.to_string()).or_default();
        list.retain(|c| c.id != contribution.id);
        list.push(contribution);
    }

    pub fn clear_ui_contributions(&self, plugin_id: &str) {
        self.ui_contributions.write().remove(plugin_id);
        let _ = self.set_overlay_visible(plugin_id, false, None);
        self.schemas.write().retain(|(pid, _), _| pid != plugin_id);

    }

    pub fn list_ui_contributions(&self) -> Vec<TwilightUiContribution> {
        self.ui_contributions
            .read()
            .values()
            .flat_map(|v| v.iter().cloned())
            .collect()
    }

    pub fn overlay_visible(&self) -> bool {
        self.overlay_state.read().0.visible
    }
    pub fn overlay_state(&self) -> OverlayRuntimeState {
        self.overlay_state.read().0.clone()
    }

    pub fn set_overlay_visible(&self, plugin_id:&str, visible:bool, opts:Option<Value>)->twilight_plugins::Result<()> {
        let mut slot=self.overlay_state.write();
        let (ov,config_owner)=&mut *slot;
        if visible{
            if let Some(owner)=ov.owner_plugin_id.as_ref().filter(|owner|owner.as_str()!=plugin_id){
                return Err(PluginError::Runtime(match self.resolved_locale() {
                    crate::i18n::AppLocale::ZhCn => format!("灵动岛已被插件 {owner} 使用"),
                    crate::i18n::AppLocale::EnUs => format!("Dynamic Island is in use by plugin {owner}"),
                }))
            }
            if let Some(config)=opts { ov.config=normalize_overlay_config(&config); }
            else if config_owner.as_deref()!=Some(plugin_id){ov.config=normalize_overlay_config(&Value::Null);}
            *config_owner=Some(plugin_id.to_owned());
            ov.owner_plugin_id=Some(plugin_id.to_owned());ov.visible=true;
        } else if ov.owner_plugin_id.as_deref()==Some(plugin_id) {
            ov.owner_plugin_id=None;ov.visible=false;
        }
        Ok(())
    }
    pub fn configure_overlay(&self,plugin_id:&str,config:&Value)->twilight_plugins::Result<Value>{
        let mut slot=self.overlay_state.write();
        let (ov,config_owner)=&mut *slot;
        if let Some(owner)=ov.owner_plugin_id.as_ref().filter(|owner|owner.as_str()!=plugin_id){
            return Err(PluginError::Runtime(match self.resolved_locale() {
                crate::i18n::AppLocale::ZhCn => format!("灵动岛已被插件 {owner} 使用"),
                crate::i18n::AppLocale::EnUs => format!("Dynamic Island is in use by plugin {owner}"),
            }))
        }
        let normalized=normalize_overlay_config(config);ov.config=normalized.clone();
        *config_owner=Some(plugin_id.to_owned());Ok(normalized)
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
    provider_audio:std::sync::OnceLock<Arc<provider_audio::Host>>,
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
            provider_audio:Default::default(),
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
        if source.starts_with("twilight-provider://audio/"){return self.provider_audio.get()?.open(source);}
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
    official_sign_in:Option<OfficialSignIn>,
    app: Arc<AppCore>,
    experience_host: Arc<DeclarativeExperienceHost>,
}

impl HostServices for TwilightRuntimeHostServices {
    fn official_ncm_login(&self,cancel:tokio::sync::oneshot::Receiver<()>)->PluginBoxFuture<'_,twilight_plugins::Result<String>> {
        let host=self.official_sign_in;
        let locale = self.app.resolved_locale();
        Box::pin(async move{
            let start=host.ok_or_else(||twilight_plugins::PluginError::Runtime(crate::i18n::pick(locale, "请使用二维码登录", "Please sign in with QR code").into()))?;
            start(cancel).await.map_err(twilight_plugins::PluginError::Runtime)
        })
    }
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

    fn player_toggle_pause(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let snap = self.app.playback().snapshot();
            let res = if snap.clock.state == PlaybackTransportState::Playing {
                self.app.playback().pause()
            } else {
                self.app.playback().play()
            };
            res.map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_stop(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.app
                .playback()
                .stop()
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_play_tracks(
        &self,
        ids: Vec<String>,
        start_index: Option<usize>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let mut items = Vec::with_capacity(ids.len());
            for id in &ids {
                if let Ok(Some(rec)) = get_track_by_id(self.app.db(), id) {
                    items.push(QueueInsertItem {
                        track_id: rec.id,
                        snapshot_json: None,
                    });
                }
            }
            if items.is_empty() {
                return Err(PluginError::NotFound(
                    crate::i18n::pick(
                        self.app.resolved_locale(),
                        "未找到可播放的本地曲目 ID",
                        "No playable local track IDs found",
                    )
                    .into(),
                ));
            }
            let idx = start_index.unwrap_or(0).min(items.len().saturating_sub(1));
            let mode = self.app.playback().snapshot().play_mode;
            self.app
                .playback()
                .load_tracks(&items, idx, mode, "plugin", true)
                .map(|st| build_player_state_json(&st))
                .map_err(|e| PluginError::Runtime(e.to_string()))
        })
    }

    fn player_set_play_mode(
        &self,
        mode: String,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let parsed = match mode.as_str() {
                "listLoop" | "list_loop" | "loop" => PlaybackOrderMode::ListLoop,
                "repeat" | "singleLoop" | "single_loop" => PlaybackOrderMode::Repeat,
                "shuffle" => PlaybackOrderMode::Shuffle,
                _ => PlaybackOrderMode::Sequential,
            };
            self.app
                .playback()
                .set_play_mode(parsed)
                .map(|st| build_player_state_json(&st))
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

    fn library_get_tracks_by_ids(
        &self,
        ids: Vec<String>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let mut out = Vec::with_capacity(ids.len());
            for id in ids {
                if let Ok(Some(rec)) = get_track_by_id(self.app.db(), &id) {
                    out.push(rec);
                }
            }
            serde_json::to_value(&out).map_err(Into::into)
        })
    }

    fn library_patch_tracks(
        &self,
        patches: Value,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let arr = patches.as_array().cloned().unwrap_or_default();
            let mut updated = Vec::new();
            for item in arr {
                let Some(id) = item.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let expected_version = item.get("expectedVersion").and_then(Value::as_i64);
                let p = item.get("patch").and_then(Value::as_object);
                let track_patch = TrackPatch {
                    expected_version,
                    title: p.and_then(|o| o.get("title")).and_then(Value::as_str).map(ToString::to_string),
                    artist: p.and_then(|o| o.get("artist")).and_then(Value::as_str).map(ToString::to_string),
                    album: p.and_then(|o| o.get("album")).and_then(Value::as_str).map(ToString::to_string),
                    album_artist: p.and_then(|o| o.get("albumArtist")).and_then(Value::as_str).map(ToString::to_string),
                    genre: p.and_then(|o| o.get("genre")).and_then(Value::as_str).map(ToString::to_string),
                    composer: p.and_then(|o| o.get("composer")).and_then(Value::as_str).map(ToString::to_string),
                    year: p.and_then(|o| o.get("year")).map(|v| v.as_i64()),
                    ..TrackPatch::default()
                };
                let rec = patch_track(self.app.db(), id, &track_patch)
                    .map_err(|e| PluginError::Runtime(e.to_string()))?;
                updated.push(rec);
            }
            serde_json::to_value(&updated).map_err(Into::into)
        })
    }

    fn library_get_cover(
        &self,
        track_id: String,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Option<String>>> {
        Box::pin(async move {
            let Ok(Some(rec)) = get_track_by_id(self.app.db(), &track_id) else {
                return Ok(None);
            };
            let Some(cover_ref) = rec.cover_ref else {
                return Ok(None);
            };
            if cover_ref.starts_with("data:") {
                return Ok(Some(cover_ref));
            }
            let cover_path = self.app.paths().cover_cache_dir.join(&cover_ref);
            let target = if cover_path.is_file() {
                cover_path
            } else {
                PathBuf::from(&cover_ref)
            };
            if target.is_file()
                && let Ok(bytes) = std::fs::read(&target)
            {
                use base64::Engine as _;
                let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
                    "image/png"
                } else if bytes.starts_with(&[0xFF, 0xD8]) {
                    "image/jpeg"
                } else {
                    "image/webp"
                };
                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                return Ok(Some(format!("data:{mime};base64,{b64}")));
            }
            Ok(None)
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

    fn library_create_playlist(
        &self,
        name: String,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let trimmed = name.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 80 {
                return Err(PluginError::InvalidInput(
                    crate::i18n::pick(
                        self.app.resolved_locale(),
                        "歌单名称长度须在 1..=80 个字符之间",
                        "Playlist name length must be between 1 and 80 characters",
                    )
                    .into(),
                ));
            }
            let id = format!("pl-plugin-{}", uuid::Uuid::new_v4());
            upsert_playlist(
                self.app.db(),
                &id,
                trimmed,
                "manual",
                "",
                None,
                false,
                None,
                None,
                &[],
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
            Ok(json!({ "id": id, "name": trimmed, "kind": "manual", "trackCount": 0 }))
        })
    }

    fn library_add_tracks_to_playlist(
        &self,
        playlist_id: String,
        track_ids: Vec<String>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let mut tracks = Vec::new();
            for tid in &track_ids {
                if let Ok(Some(rec)) = get_track_by_id(self.app.db(), tid) {
                    tracks.push(rec);
                }
            }
            let (pid, added) = append_tracks_to_manual_playlist(
                self.app.db(),
                Some(&playlist_id),
                "",
                &tracks,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
            Ok(json!({ "playlistId": pid, "added": added }))
        })
    }

    fn library_remove_tracks_from_playlist(
        &self,
        playlist_id: String,
        track_ids: Vec<String>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let mut tracks = Vec::new();
            for tid in &track_ids {
                if let Ok(Some(rec)) = get_track_by_id(self.app.db(), tid) {
                    tracks.push(rec);
                }
            }
            let removed =
                remove_tracks_from_manual_playlist(self.app.db(), &playlist_id, &tracks)
                    .map_err(|e| PluginError::Runtime(e.to_string()))?;
            Ok(json!({ "playlistId": playlist_id, "removed": removed }))
        })
    }

    fn library_import_playlists(
        &self,
        request: Value,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        let db = self.app.db().clone();
        Box::pin(async move {
            twilight_db::plugin_playlist_import::normalize_request(&request)
                .map_err(|error| PluginError::InvalidInput(error.to_string()))?;
            let result = tokio::task::spawn_blocking(move || {
                twilight_db::plugin_playlist_import::import(&db, &request)
            }).await
                .map_err(|error| PluginError::Runtime(error.to_string()))
                .and_then(|result| result.map_err(|error| PluginError::Runtime(error.to_string())));
            let results = match result {
                Ok(results) => results,
                Err(error) => {
                    self.experience_host.push_notification(OverlayNotification {
                        kind: "error".into(),
                        message: format!("插件导入歌单失败：{error}"),
                        duration_ms: Some(10_000),
                    });
                    return Err(error);
                }
            };
            let matched = results.iter().map(|item| item.imported_count).sum::<usize>();
            let unresolved = results.iter().map(|item| item.unresolved_entries).sum::<usize>();
            let count = results.len();
            self.experience_host.push_notification(OverlayNotification {
                kind: if matched > 0 { "success" } else { "warning" }.into(),
                message: if matched > 0 {
                    format!("已从 {count} 个歌单导入 {matched} 首到本地歌单")
                        + &if unresolved > 0 { format!("，{unresolved} 首不在本地音乐库中") } else { String::new() }
                } else {
                    format!("{count} 个歌单里的曲目都不在本地音乐库中，未导入任何歌曲")
                },
                duration_ms: Some(8_000),
            });
            Ok(json!({
                "importedPlaylists": results.len(),
                "matchedTracks": matched,
                "unresolvedEntries": unresolved,
                "results": results,
            }))
        })
    }

    fn app_settings_get(
        &self,
        key: Option<String>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let val = serde_json::to_value(self.app.settings().snapshot())?;
            if let Some(k) = key {
                Ok(val.get(&k).cloned().unwrap_or(Value::Null))
            } else {
                Ok(val)
            }
        })
    }

    fn app_settings_update(
        &self,
        patch: Value,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let patch_obj = patch.as_object().cloned().ok_or_else(|| {
                PluginError::InvalidInput("appSettings.update expects an object patch".into())
            })?;
            let current = serde_json::to_value(self.app.settings().snapshot())?;
            let mut merged = current.as_object().cloned().unwrap_or_default();
            for (k, v) in patch_obj {
                merged.insert(k, v);
            }
            let next_settings: AppSettings = serde_json::from_value(Value::Object(merged))
                .map_err(|e| PluginError::InvalidInput(format!("invalid settings patch: {e}")))?;
            let saved = self
                .app
                .settings()
                .update(|s| *s = next_settings)
                .map_err(|e| PluginError::Runtime(e.to_string()))?;
            serde_json::to_value(saved).map_err(Into::into)
        })
    }

    fn clipboard_read_text(&self) -> PluginBoxFuture<'_, twilight_plugins::Result<String>> {
        Box::pin(async {
            Ok(hub_plugins::platform_clipboard_read(
                &self.experience_host.clipboard_fallback,
            ))
        })
    }

    fn clipboard_write_text(
        &self,
        text: String,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        Box::pin(async move {
            hub_plugins::platform_clipboard_write(&self.experience_host.clipboard_fallback, text)
        })
    }

    fn register_ui_contribution(
        &self,
        plugin_id: &str,
        contribution: TwilightUiContribution,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        Box::pin(async move {
            self.experience_host
                .record_ui_contribution(&pid, contribution);
            Ok(())
        })
    }

    fn overlay_show(
        &self,
        plugin_id: &str,
        opts: Option<Value>,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        Box::pin(async move {
            self.experience_host.set_overlay_visible(&pid, true, opts)
        })
    }

    fn overlay_hide(&self, plugin_id: &str) -> PluginBoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        Box::pin(async move {
            self.experience_host.set_overlay_visible(&pid, false, None)
        })
    }

    fn overlay_configure(
        &self,
        plugin_id: &str,
        config: Value,
    ) -> PluginBoxFuture<'_, twilight_plugins::Result<Value>> {
        let pid = plugin_id.to_string();
        Box::pin(async move { self.experience_host.configure_overlay(&pid, &config) })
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

/// Observations taken from the running LAN server. Configuration alone is not a listener.
#[derive(Clone, Debug)]
pub struct RemoteListenerSnapshot {
    pub paired:bool,
    pub address: SocketAddr,
    pub name: String,
    pub full_control: bool,
    pub clients: usize,
    pub pin: String,
    pub pending: Vec<twilight_bridge::RemotePairingRequest>,
    pub trusted: Vec<twilight_bridge::RemoteTrustedDevice>,
    pub urls: Vec<String>,
    pub qr_data_uri: Option<String>,
    pub discovery_status: String,
    pub discovery_error: Option<String>,
    pub server_id: String,
    pub tls_fingerprint: Option<String>,
}
/// Integrated Zone / Bridge / Cast / LAN Remote manager inside [`TwilightRuntime`].
pub struct ZoneRuntimeManager {
    catalog_path: PathBuf,
    catalog: SyncRwLock<GroupCatalog>,
    pub(crate) zones_store_path: PathBuf,
    pub(crate) zone_sessions: SyncRwLock<hub_zones::ZoneSessionsStore>,
    pub(crate) independent_decks: SyncMutex<HashMap<String,hub_zones::zone_deck::IndependentDeck>>,
    pub(crate) independent_lane: AsyncMutex<()>,
    pub(crate) group_lane:AsyncMutex<()>,
    pub(crate) zone_senders: AsyncMutex<HashMap<String, Arc<BridgeSender>>>,
    pub(crate) sync_group_runtime: SyncRwLock<HashMap<String, hub_zones::SyncGroupRuntimeMeta>>,
    pub(crate) sync_group_engines: AsyncMutex<HashMap<String, hub_zones::zone_transitions::GroupPlaybackRun>>,
    pub(crate) bridge_host: AsyncMutex<hub_zones::ExtendedBridgeHost>,
    pub(crate) cast_devices: SyncRwLock<Vec<CastDeviceInfo>>,
    cast_clock:SyncMutex<cast_transport::State>,
    cast_playback:std::sync::OnceLock<std::sync::Weak<crate::playback::PlaybackCoordinator>>,
    cast_lane: AsyncMutex<()>,
    cast_generation:tokio::sync::watch::Sender<u64>,
    cast_lease: SyncMutex<Option<cast_media::CastLease>>,
    cast_selected_only: AtomicBool, // target chosen, but no LOAD dispatched
    pub(crate) active_zone: SyncRwLock<ActiveAudioZone>,
    bridge_sender: AsyncMutex<Option<BridgeSender>>,
    desktop_bridge: desktop_bridge::DesktopBridge,
    desktop_sent: std::sync::atomic::AtomicU64,
    sync_group: AsyncMutex<Option<ActiveSyncGroupSession>>,
    pub(crate) dlna: DlnaClient,
    pub(crate) chromecast: AsyncMutex<Option<ChromecastClient>>,
    pub(crate) remote_server: AsyncMutex<Option<RemoteHttpServer>>,
    pub(crate) discovery_advertiser: AsyncMutex<Option<twilight_bridge::CoreDiscoveryAdvertiser>>,
    pub(crate) discovery_status: SyncRwLock<String>,
    pub(crate) discovery_error: SyncRwLock<Option<String>>,
    desktop_remote_lane: AsyncMutex<()>,
    desktop_remote_error: SyncRwLock<Option<String>>,
    settings: std::sync::OnceLock<std::sync::Weak<crate::settings::SettingsStore>>,
}

impl ZoneRuntimeManager {
    pub fn attach_settings(&self, settings: &Arc<crate::settings::SettingsStore>) {
        let _ = self.settings.set(Arc::downgrade(settings));
        if settings.resolved_locale() == crate::i18n::AppLocale::EnUs {
            let mut status = self.discovery_status.write();
            if *status == "未启动" {
                *status = "Not started".to_string();
            }
        }
    }

    pub fn resolved_locale(&self) -> crate::i18n::AppLocale {
        self.settings
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map(|s| s.resolved_locale())
            .unwrap_or(crate::i18n::AppLocale::ZhCn)
    }

    fn load(catalog_path: PathBuf, zones_store_path: PathBuf, db:&twilight_db::TwilightDb) -> CoreResult<Self> {
        Self::load_for(catalog_path, zones_store_path, db, crate::i18n::AppLocale::ZhCn)
    }

    fn load_for(catalog_path: PathBuf, zones_store_path: PathBuf, db:&twilight_db::TwilightDb, locale: crate::i18n::AppLocale) -> CoreResult<Self> {
        let catalog = GroupCatalog::load_or_empty(&catalog_path)?;
        let zone_sessions = hub_zones::ZoneSessionsStore::load_or_default(&zones_store_path);
        let groups=hub_zones::zone_group_queue::load_for(db,&zone_sessions,&catalog,locale);
        Ok(Self {
            catalog_path,
            catalog: SyncRwLock::new(catalog),
            zones_store_path,
            zone_sessions: SyncRwLock::new(zone_sessions),
            independent_decks: SyncMutex::new(HashMap::new()),
            independent_lane: AsyncMutex::new(()),
            group_lane:AsyncMutex::new(()),
            zone_senders: AsyncMutex::new(HashMap::new()),
            sync_group_runtime: SyncRwLock::new(groups),
            sync_group_engines: AsyncMutex::new(HashMap::new()),
            bridge_host: AsyncMutex::new(hub_zones::ExtendedBridgeHost::default()),
            cast_devices: SyncRwLock::new(Vec::new()),
            cast_clock:Default::default(),cast_playback:Default::default(),cast_lane: AsyncMutex::new(()),cast_generation:tokio::sync::watch::channel(0).0,cast_lease:SyncMutex::new(None),cast_selected_only:AtomicBool::new(false),
            active_zone: SyncRwLock::new(ActiveAudioZone::Local),
            bridge_sender: AsyncMutex::new(None),
            desktop_bridge: Default::default(),
            desktop_sent: Default::default(),
            sync_group: AsyncMutex::new(None),
            dlna: DlnaClient::new(),
            chromecast: AsyncMutex::new(None),
            remote_server: AsyncMutex::new(None),
            discovery_advertiser: AsyncMutex::new(None),
            discovery_status: SyncRwLock::new("未启动".to_string()),
            discovery_error: SyncRwLock::new(None),
            desktop_remote_lane: AsyncMutex::new(()),
            desktop_remote_error: SyncRwLock::new(None),
            settings: std::sync::OnceLock::new(),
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
        let mut next=guard.clone();
        next.upsert(descriptor)?;
        next.save_atomic(&self.catalog_path)?;
        *guard=next;
        Ok(())
    }

    /// Removes a Sync Group by ID and updates `audio-sync-groups.json` if found.
    pub fn remove_sync_group(&self, group_id: &str) -> CoreResult<bool> {
        let mut guard = self.catalog.write();
        let mut next=guard.clone();
        let removed = next.remove(group_id);
        if removed {
            next.save_atomic(&self.catalog_path)?;
            *guard=next;
        }
        Ok(removed)
    }

    /// Accesses the shared [`DlnaClient`] for discovery and UPnP SOAP control.
    pub fn dlna_client(&self) -> &DlnaClient {
        &self.dlna
    }

    fn next_cast_intent(&self)->u64{let mut next=0;self.cast_generation.send_modify(|g|{*g=g.wrapping_add(1);next=*g;});next}
    /// Caller owns cast_lane. A failed STOP keeps the active receiver and lease.
    async fn release_remote_zone_transports(&self)->CoreResult<()> { self.release_cast_outputs(false).await }
    async fn release_cast_outputs(&self,keep_selected:bool)->CoreResult<()> {
        let lease=self.cast_lease.lock().as_ref().map(|l|(l.device.clone(),l.stop_acknowledged));
        let active=self.active_zone.read().clone();
        let stop=match lease {
            Some((_,true))=>None,
            Some((device,false))=>Some((device.protocol.clone(),Some(device))),
            None if self.cast_selected_only.load(Ordering::Acquire)=>None,
            None=>match &active {ActiveAudioZone::Dlna{device}=>Some((twilight_bridge::CastProtocol::Dlna,Some(device.clone()))),ActiveAudioZone::Chromecast{..}=>Some((twilight_bridge::CastProtocol::Chromecast,None)),_=>None}
        };
        if let Some((protocol,device))=stop {
            match protocol {
                twilight_bridge::CastProtocol::Dlna=>self.dlna.stop(&device.unwrap()).await?,
                twilight_bridge::CastProtocol::Chromecast=>self.chromecast.lock().await.as_ref().ok_or_else(||CoreError::Conflict(crate::i18n::pick(self.resolved_locale(), "投送接收端会话已丢失", "Cast receiver session was lost").into()))?.stop().await?,
            }
        }
        {let mut owner=self.cast_lease.lock();if let Some(lease)=owner.as_mut(){lease.stop_acknowledged=true;lease.release()?;}owner.take();}
        self.cast_selected_only.store(false,Ordering::Release);
        if !keep_selected {if let Some(pb)=self.cast_playback.get().and_then(std::sync::Weak::upgrade){pb.cast_release();} *self.cast_clock.lock()=Default::default();}
        if matches!(active,ActiveAudioZone::Dlna{..}|ActiveAudioZone::Chromecast{..}){*self.active_zone.write()=ActiveAudioZone::Local;}
        self.desktop_bridge.release_for(self.resolved_locale()).await;
        if let Some(mut sender) = self.bridge_sender.lock().await.take() {
            sender.close().await;
        }
        if let Some(mut group) = self.sync_group.lock().await.take() {
            let _ = group.engine.pause().await;
        }
        if let Some(mut cast) = self.chromecast.lock().await.take() {
            cast.close().await;
        }
        Ok(())
    }
}

/// Live status for NetEase listening history sync (`NcmListeningSyncSetting.vue`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningSyncLiveStatus {
    pub enabled: bool,
    pub available: bool,
    pub last_submitted_title: Option<String>,
    pub last_submitted_seconds: Option<u64>,
    pub last_error: Option<String>,
}

/// Top-level unified domain hub binding [`AppCore`] to `twilight-network`, `twilight-plugins`,
/// `twilight-bridge`, `tae`, `twilight-db`, `twilight-media`, and `twilight-theme`.
pub struct TwilightRuntime {
    cast_io: Arc<IoRuntimeGuard>,
    cast_jobs:std::sync::OnceLock<tokio::sync::mpsc::UnboundedSender<cast_transport::Job>>,
    cast_user_epoch:std::sync::atomic::AtomicU64,
    remote_views: parking_lot::Mutex<remote_catalog::Handles>,
    web_queue_stamp:parking_lot::Mutex<remote_catalog::WebQueueStamp>,
    remote_artwork:remote_catalog::ArtworkPreview,
    remote_rpc: parking_lot::Mutex<remote_bridge::protocol::State>,
    remote_plugins: AsyncMutex<remote_bridge::protocol::PluginState>,
    remote_dsp: AsyncMutex<remote_bridge::protocol::DspState>,
    weak: std::sync::Weak<Self>,
    requested_metadata: AsyncMutex<Option<requested_metadata::Owner>>,
    rhine_documents: Arc<SyncMutex<rhine::Documents>>,
    metadata_stopped: AtomicBool,
    discovery_station_task: SyncMutex<Option<tokio::task::JoinHandle<()>>>,
    metadata_watch: parking_lot::Mutex<Option<tokio::task::JoinHandle<()>>>,
    podcast_scheduler: parking_lot::Mutex<Option<tokio::task::JoinHandle<()>>>,
    podcast_progress: Arc<podcast_progress::Observer>,
    podcast_shutdown: tokio::sync::watch::Sender<bool>,
    scrobble_watch: parking_lot::Mutex<Option<tokio::task::JoinHandle<()>>>,
    scrobble_status: SyncRwLock<ListeningSyncLiveStatus>,
    metadata_provider_epochs: SyncMutex<HashMap<String, u64>>,
    config: TwilightRuntimeConfig,
    app: Arc<AppCore>,
    network_sources: Arc<NetworkSourcesManager>,
    network_library_store: NetworkLibraryStore,
    network_entries_cache: Arc<SyncRwLock<HashMap<String, NetworkEntry>>>,
    artwork:Arc<ArtworkBroker>,
    network_input_provider: Arc<CoreNetworkInputProvider>,
    radio: RadioService,
    radio_browser: RadioBrowserClient,
    podcasts: PodcastService,
    http: ProxyAwareHttpClient,
    lyric_web: playing_sources::WebCache,
    current_favorite:current_favorite::Owner,
    provider_browse:AsyncMutex<Option<Arc<provider_browse::Service>>>,
    movie_lookup: AsyncMutex<Option<Arc<twilight_plugins::movie_lookup::MovieLookup>>>,
    ncm_gateway: PureRustNcmGateway,
    ncm_listening_sync: CoreNcmListeningSync,
    ncm_song_cache: NcmSongCache,
    ncm_cloud_transfer: CoreNcmCloudTransferService,
    qishui_auth: QishuiAuthBridge,
    collection_index: Arc<twilight_db::collection_search::CollectionIndexCache>,
    plugin_manager: Arc<PluginManager>,
    pub(crate) plugin_index: PluginIndexService,
    pub(crate) plugin_index_url: String,
    pub(crate) plugin_index_trust_error: Option<String>,
    downloads: Arc<provider_downloads::CoreDownloadsService>,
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
        cast_media::paths::initialize_cache_layout(Path::new(&settings.music_cache_path));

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
        #[cfg(feature="provider-fixtures")]
        let http=if config.offline_bilibili_fixture{http.with_offline_bili()}else{http};

        #[cfg(feature="provider-fixtures")] let http=if let Some(dir)=config.offline_ncm_media.as_ref(){http.with_offline_ncm(dir)}else{http};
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
        experience_host.attach_settings(app.settings());
        let host_services: Arc<dyn HostServices> = Arc::new(TwilightRuntimeHostServices {
            app: Arc::clone(&app), official_sign_in:config.official_sign_in,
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
        let plugin_index_init =
            hub_plugins::build_plugin_index_service(&plugin_data_root, config.allow_loopback_http);
        let plugin_cfg = PluginManagerConfig {
            plugins_dir,
            bundled_plugins_dir,
            state_file: plugin_data_root.join("plugin-states.json"),
            data_root: plugin_data_root,
            host_version: hub_plugins::PLUGIN_HOST_COMPAT_VERSION.to_string(),
            allow_loopback_http: config.allow_loopback_http,
            idle_hibernate_ms: config.plugin_idle_hibernate_ms,
            official_ncm_login_available: config.official_ncm_login_available && config.official_sign_in.is_some(),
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
        let zones_store_path = config.paths.data_dir.join("zones-sessions.json");
        let zones = Arc::new(ZoneRuntimeManager::load_for(
            sync_groups_catalog_path,
            zones_store_path,
            app.db(),
            app.resolved_locale(),
        )?);
        zones.attach_settings(app.settings());

        let artwork=ArtworkBroker::new(plugin_manager.clone(),http.clone(),app.settings().clone(),config.paths.legacy_userdata_dir.as_deref(),&io_runtime);
        let audio=Arc::new(provider_audio::Host::new(plugin_manager.clone(),config.paths.cache_dir.join("ncm-cache"),app.playback().provider_slots.clone(),io_runtime.clone()));
        audio.attach_settings(app.settings());
        let _=network_input_provider.provider_audio.set(audio);
        app.playback().provider_slots.attached.store(true,Ordering::Release);
        let (podcast_shutdown, _) = tokio::sync::watch::channel(false);
        let podcast_progress = podcast_progress::Observer::start(podcasts.clone(), &io_runtime);
        let _ = app.playback().podcast_progress.set(podcast_progress.clone());
        let downloads = provider_downloads::CoreDownloadsService::with_artwork(
            Arc::clone(&app),
            Arc::clone(&plugin_manager),
            http.clone(),
            Some(artwork.clone()),
        );
        let initial_sync_status = ListeningSyncLiveStatus {
            enabled: settings.ncm_listening_sync_enabled,
            available: true,
            ..Default::default()
        };

        let _=zones.cast_playback.set(Arc::downgrade(app.playback()));
        let rt=Arc::new_cyclic(|weak| Self {
            cast_io:io_runtime.clone(),cast_jobs:Default::default(),cast_user_epoch:Default::default(),remote_views: Default::default(),
            web_queue_stamp:Default::default(),
            remote_artwork:Default::default(),
            remote_rpc:Default::default(),
            remote_plugins:AsyncMutex::new(remote_bridge::protocol::PluginState::new(config.remote_plugin_management, config.headless)),
            remote_dsp:Default::default(),
            weak: weak.clone(),
            requested_metadata: Default::default(),
            rhine_documents: Default::default(),
            metadata_stopped: AtomicBool::new(false),
            discovery_station_task: Default::default(),
            metadata_watch: Default::default(),
            podcast_scheduler: Default::default(),
            podcast_progress,
            podcast_shutdown,
            scrobble_watch: Default::default(),
            scrobble_status: SyncRwLock::new(initial_sync_status),
            metadata_provider_epochs: Default::default(),
            collection_index: Arc::new(twilight_db::collection_search::CollectionIndexCache::new(
                app.db().clone(),
            )),
            config,
            app,
            network_sources,
            network_library_store,
            network_entries_cache,
            artwork,
            network_input_provider,
            radio,
            radio_browser,
            podcasts,
            http,
            lyric_web: Default::default(),
            current_favorite:Default::default(),
            provider_browse:Default::default(),
            movie_lookup: Default::default(),
            ncm_gateway,
            ncm_listening_sync,
            ncm_song_cache,
            ncm_cloud_transfer,
            qishui_auth,
            plugin_manager,
            plugin_index: plugin_index_init.service,
            plugin_index_url: plugin_index_init.index_url,
            plugin_index_trust_error: plugin_index_init.trust_store_error,
            downloads,
            experience_host,
            zones,
        });
        let _=rt.app.playback().cast_route.owner.set(Arc::downgrade(&rt));
        Ok(rt)
    }

    /// Constructs [`TwilightRuntime`] and executes [`Self::initialize_async`]
    /// (plugin discovery + bundled NCM auto-bootstrap + initial network cache warm).
    pub async fn bootstrap(config: TwilightRuntimeConfig) -> CoreResult<Arc<Self>> {
        let rt = Self::new(config)?;
        rt.initialize_async().await?;
        rt.restore_configured_remote().await;
        Ok(rt)
    }

    /// Discovers plugins, auto-activates ALL enabled plugins (Provider, Ui, Tool, Theme, Dsp),
    /// and pre-warms cached `network-sources/library.json` entries for immediate `InputProvider` opens.
    pub async fn initialize_async(&self) -> CoreResult<PluginStartupPlan> {
        self.warm_network_entries_cache().await;
        let plan = self.plugin_manager.discover_plugins().await?;
        let descriptors = self.plugin_manager.list_descriptors().await;
        for id in &plan.ordered_ids {
            if descriptors.iter().any(|d| {
                d.manifest.id == *id
                    && d.enabled
                    && d.manifest.main.is_some()
                    && (!d.built_in || self.config.auto_activate_bundled_providers)
                    && (!self.config.headless || !d.manifest.plugin_type.iter().any(|kind| matches!(kind,
                        twilight_plugins::TwilightPluginType::Ui | twilight_plugins::TwilightPluginType::Theme | twilight_plugins::TwilightPluginType::Dsp)))
            }) && let Err(err) = self.plugin_manager.ensure_plugin_active(id).await
            {
                warn!("unable to start enabled plugin {id}: {err}");
            }
        }
        self.restore_discovery_station()?;
        self.watch_metadata_configuration();
        {
            let mut sched = self.podcast_scheduler.lock();
            if sched.is_none() {
                let _ = self.podcast_shutdown.send(false);
                *sched = Some(twilight_network::spawn_refresh_scheduler(
                    self.podcasts.clone(),
                    None,
                    self.podcast_shutdown.subscribe(),
                ));
            }
        }
        self.watch_ncm_listening_sync();
        let p = self.app.settings().snapshot().music_identification;
        if (twilight_db::metadata_work::library_work_pending(self.app.db())?
            || (p.new_imports || p.history) && p.setup.as_deref() != Some("pending"))
            && let Err(err) = self.metadata_owner().await
        {
            warn!("requested metadata recovery postponed: {err}");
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
    pub fn artwork(&self)->&Arc<ArtworkBroker>{&self.artwork}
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
    pub async fn refresh_proxy_preferences(&self) {
        self.http
            .update_config(build_proxy_config(&self.app.settings().snapshot()))
            .await;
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

    /// Configures or clears the native QQ Music official WebView2 sign-in handler exposed to
    /// `twilight.qqmusicAuth.officialLogin`.
    pub fn set_qqmusic_official_sign_in(&self, handler: Option<OfficialSignIn>) {
        let wrapped = handler.map(
            |f| -> twilight_plugins::runtime::qishui::QqMusicOfficialSignIn {
                Arc::new(move |cancel| f(cancel))
            },
        );
        self.plugin_manager.set_qqmusic_official_sign_in(wrapped);
    }

    /// Resolve media for a real queue occurrence. Keep public search outside the UI
    /// thread and only instantiate the portable movie service when a surface needs it.
    pub async fn playing_movie(&self, entry:twilight_db::queue::QueueEntryView, quality:&str, source:&str, force:bool)
      -> std::result::Result<Option<twilight_plugins::mv_media::ProviderMovie>,String> {
        let app=self.app.clone();
        let dto=tokio::task::spawn_blocking(move ||playing_sources::occurrence_dto(&app,&entry)).await.map_err(|e|e.to_string())??;
        if matches!(dto["source"].as_str(),Some("radio"|"podcast")){return Ok(None);}
        let locale = self.app.resolved_locale();
        let service={
            let mut slot=self.movie_lookup.lock().await;
            if self.metadata_stopped.load(Ordering::Acquire){return Err(crate::i18n::pick(locale, "播放器正在关闭", "Player is shutting down").into());}
            if slot.is_none(){*slot=Some(Arc::new(twilight_plugins::movie_lookup::MovieLookup::start(self.plugin_manager.clone(),self.http.clone()).await.map_err(|e|e.to_string())?))}
            slot.as_ref().unwrap().clone()
        };
        service.resolve(dto,quality,source,force).await.map_err(|e|e.to_string())
    }

    /// Zero-WebView2 `rquickjs` plugin host manager.
    pub fn plugin_manager(&self) -> &Arc<PluginManager> {
        &self.plugin_manager
    }

    /// Provider download task manager (`CoreDownloadsService`).
    pub fn downloads(&self) -> &Arc<provider_downloads::CoreDownloadsService> {
        &self.downloads
    }

    /// Read-only NetEase toplists accessor for Home / Discovery consumers (`F3 OnlineHome`).
    pub async fn ncm_toplists(
        &self,
        force: bool,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<Vec<Value>> {
        let ctx = self
            .discovery_context(DiscoveryKind::Home, Some("ncm".into()), cancel.clone())
            .await?;
        self.discovery_charts(&ctx, force, &cancel).await
    }

    /// Current live status of NetEase listening sync (`NcmListeningSyncSetting`).
    pub fn ncm_listening_sync_status(&self) -> ListeningSyncLiveStatus {
        let mut s = self.scrobble_status.read().clone();
        s.enabled = self.app.settings().snapshot().ncm_listening_sync_enabled;
        s
    }

    /// Updates `ncm_listening_sync_enabled` in settings and refreshes live sync status.
    pub fn set_ncm_listening_sync_enabled(&self, enabled: bool) -> CoreResult<ListeningSyncLiveStatus> {
        self.app
            .update_settings(|s| s.ncm_listening_sync_enabled = enabled)?;
        {
            let mut guard = self.scrobble_status.write();
            guard.enabled = enabled;
            if !enabled {
                guard.last_error = None;
            }
        }
        Ok(self.ncm_listening_sync_status())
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

    /// Directory playback captures the real, ordered browse result without starting a new
    /// transport session for each audio file. Each queue snapshot keeps its full source.
    pub fn play_network_directory(
        &self,
        entries: &[NetworkEntry],
    ) -> CoreResult<PlaybackCoordinatorState> {
        self.queue_network_selection(entries,None,NetworkPageTransport::PlayDirectory)
    }

    /// Network page controls: Play replaces the queue; Enqueue appends without changing transport.
    pub fn queue_network_selection(&self,entries:&[NetworkEntry],profile_name:Option<&str>,intent:NetworkPageTransport)->CoreResult<PlaybackCoordinatorState>{
        let locale = self.app.resolved_locale();
        if entries.is_empty()
            || entries
                .iter()
                .any(|e| e.kind != twilight_network::NetworkEntryKind::Audio)
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "目录没有可播放的歌曲",
                "Folder has no playable tracks",
            )));
        }
        if self.app.playback().native().is_none() {
            return Err(CoreError::NotFound(
                crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable").into(),
            ));
        }
        self.cache_network_entries(entries);
        let items = entries
            .iter()
            .map(|entry| {
                Self::named_network_queue_item(
                    entry,
                    build_network_entry_uri(&entry.profile_id, &entry.id, true),
                    profile_name,
                    profile_name.is_none() || intent==NetworkPageTransport::PlayEntry,
                )
            })
            .collect::<Vec<_>>();
        if intent==NetworkPageTransport::EnqueueEntry {return self.app.playback().enqueue_items(&items,false)}
        self.app.playback().load_tracks(
            &items,
            0,
            self.app.playback().snapshot().play_mode,
            "network",
            true,
        )
    }

    fn network_queue_item(entry:&NetworkEntry,source:String)->QueueInsertItem { Self::named_network_queue_item(entry,source,None,true) }
    fn named_network_queue_item(entry: &NetworkEntry, source: String, profile_name: Option<&str>,use_metadata:bool) -> QueueInsertItem {
        let meta = entry.metadata.as_ref().filter(|_|use_metadata);
        let fallback_title=if profile_name.is_some(){entry.name.rsplit_once('.').map(|(stem,_)|stem).filter(|s|!s.is_empty()).unwrap_or(&entry.name)}else{&entry.name};
        let id = format!("net:{}:{}", entry.profile_id, entry.id);
        let snap = json!({"id":id,"source":"network","streamUrl":source,"networkEntryId":entry.id,"profileId":entry.profile_id,"networkSource":{"profileId":entry.profile_id,"entry":entry},"title":meta.and_then(|m|m.title.as_deref()).unwrap_or(fallback_title),"artist":meta.and_then(|m|m.artist.as_deref()).unwrap_or(profile_name.unwrap_or("")),"album":meta.and_then(|m|m.album.as_deref()).unwrap_or(profile_name.unwrap_or("")),"duration":meta.and_then(|m|m.duration_secs).unwrap_or_default(),"protocol":entry.protocol.as_str()});
        QueueInsertItem {
            track_id: id,
            snapshot_json: Some(snap.to_string()),
        }
    }

    pub async fn clear_network_playback_cache(&self) -> CoreResult<u64> {
        let mut pinned = std::collections::HashSet::new();
        if let Some(window) = self.app.playback().snapshot().window {
            for row in window.current.iter().chain(window.next.iter()) {
                let snapshot: Option<Value> = row
                    .snapshot_json
                    .as_deref()
                    .and_then(|s| serde_json::from_str(s).ok());
                if let Some(s) = snapshot {
                    if let Some(id) = s["networkEntryId"]
                        .as_str()
                        .or_else(|| s["networkSource"]["entry"]["id"].as_str())
                    {
                        pinned.insert(id.to_owned());
                    }
                    for field in ["source", "filePath", "streamUrl"] {
                        if let Some(name) = s[field]
                            .as_str()
                            .and_then(|v| std::path::Path::new(v).file_stem())
                            .and_then(|n| n.to_str())
                        {
                            pinned.insert(name.into());
                        }
                    }
                }
                if let Some(track) = &row.track
                    && let Some(name) = std::path::Path::new(&track.portable_path)
                        .file_stem()
                        .and_then(|n| n.to_str())
                {
                    pinned.insert(name.to_owned());
                }
            }
        }
        let cache = self.network_sources.cache();
        Ok(cache
            .clear_unpinned_cache(cache.cache_root(), &pinned)
            .await?)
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

        let item = Self::network_queue_item(entry, source);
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
            "source": "radio",
            "streamUrl": station.url,
            "url": station.url,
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

    /// Selecting a saved station replaces the current queue (unlike explicit enqueue).
    pub async fn play_saved_radio_station(&self, id: &str) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        let station = self
            .radio
            .list_stations()
            .await?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "电台已不存在", "Radio station no longer exists")
                        .into(),
                )
            })?;
        let url = twilight_network::adapters::validate_http_url(
            &station.url,
            station.allow_insecure_http,
        )?;
        let item = QueueInsertItem {
            track_id: format!("radio:{}",station.id),
            snapshot_json: Some(json!({"source":"radio","radioStationId":station.id,"streamUrl":url.as_str(),
                "title":station.name,"artist":crate::i18n::pick(locale, "网络电台", "Internet Radio"),"album":"Radio","cover":station.favicon_url,"duration":0}).to_string()),
        };
        let state = self.app.playback().play_stream_page_window(
            &[item],
            0,
            0.,
            0.,
            crate::playback::StreamPage::Radio,
        );
        self.refresh_remote_snapshot().await;
        state
    }

    fn podcast_queue_item(
        subscription: &PodcastSubscription,
        episode: &PodcastEpisode,
        duration: f64,
    ) -> QueueInsertItem {
        let track_id = if episode.id.starts_with("podcast:") {
            episode.id.clone()
        } else {
            twilight_network::build_podcast_track_id(&subscription.id, &episode.guid)
        };
        let cover = episode
            .image_url
            .as_ref()
            .or(subscription.image_url.as_ref());
        let snap = json!({
            "id": track_id,
            "source": "podcast",
            "streamUrl": episode.audio_url,
            "url": episode.audio_url,
            "sourceUrl": episode.audio_url,
            "title": episode.title,
            "artist": subscription.author.clone().unwrap_or_else(|| subscription.title.clone()),
            "album": subscription.title,
            "duration": duration,
            "cover": cover,
            "coverUrl": cover,
            "podcastSubscriptionId": subscription.id,
            "podcastEpisodeId": episode.id,
            "podcastGuid": episode.guid,
        });
        QueueInsertItem {
            track_id,
            snapshot_json: Some(snap.to_string()),
        }
    }

    /// The page supplies the exact ordered GUIDs it showed. Resolve only through the
    /// selected subscription; a refreshed-away row must never select a different episode.
    pub async fn play_podcast_page(
        &self,
        subscription_id: &str,
        displayed: &[String],
        selected_guid: &str,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        let sub = self
            .podcasts
            .list_subscriptions()
            .await?
            .into_iter()
            .find(|s| s.id == subscription_id)
            .ok_or_else(|| {
                CoreError::InvalidArgument(
                    crate::i18n::pick(
                        locale,
                        "播客订阅不存在",
                        "Podcast subscription does not exist",
                    )
                    .into(),
                )
            })?;
        let by_guid: std::collections::HashMap<_, _> =
            sub.episodes.iter().map(|e| (e.guid.as_str(), e)).collect();
        let mut seen = std::collections::HashSet::new();
        let mut items = Vec::with_capacity(displayed.len());
        let mut picked = None;
        for guid in displayed {
            if guid.is_empty() || !seen.insert(guid.as_str()) {
                return Err(CoreError::InvalidArgument(
                    crate::i18n::pick(
                        locale,
                        "播客列表中有重复或空的剧集标识",
                        "Podcast list contains duplicate or empty episode IDs",
                    )
                    .into(),
                ));
            }
            let ep = by_guid
                .get(guid.as_str())
                .ok_or_else(|| {
                    CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "播客列表已刷新，请重新选择剧集",
                            "Podcast list refreshed; please select the episode again",
                        )
                        .into(),
                    )
                })?;
            let url = twilight_network::adapters::validate_http_url(
                &ep.audio_url,
                sub.allow_insecure_http,
            )?;
            if !url.username().is_empty() || url.password().is_some() {
                return Err(CoreError::InvalidArgument(
                    crate::i18n::pick(
                        locale,
                        "播客音频地址不能携带登录凭据",
                        "Podcast audio URL must not contain login credentials",
                    )
                    .into(),
                ));
            }
            let duration = ep
                .portable_duration_seconds
                .unwrap_or(ep.duration_secs.unwrap_or_default() as f64)
                .max(0.);
            let item = Self::podcast_queue_item(&sub, ep, duration);
            let canonical = twilight_network::build_podcast_track_id(&sub.id, &ep.guid);
            if item.track_id != canonical {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "播客剧集不属于此订阅",
                        "Podcast episode does not belong to this subscription",
                    )
                    .into(),
                ));
            }
            if guid == selected_guid {
                let resume = podcast_page_start_position(ep.progress_secs, duration);
                picked = Some((items.len(), resume, duration));
            }
            items.push(item);
        }
        let (index, pos, duration) = picked.ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "所选剧集不在当前显示列表中",
                    "Selected episode is not in the currently displayed list",
                )
                .into(),
            )
        })?;
        let rate = self.podcasts.get_default_playback_rate().await?;
        let state = self.app.playback().play_stream_page_window(
            &items,
            index,
            pos,
            duration,
            crate::playback::StreamPage::Podcast {rate: f64::from(rate)},
        )?;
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
        let item = Self::podcast_queue_item(
            subscription,
            episode,
            episode.duration_secs.unwrap_or(0) as f64,
        );
        let mut state = self.app.playback().enqueue_items(&[item], auto_play)?;
        let near_end = episode
            .duration_secs
            .is_some_and(|d| d > 0 && episode.progress_secs >= (d as f64) * 0.95);
        if auto_play && !episode.completed && episode.progress_secs >= 5.0 && !near_end {
            if let Ok(sought) = self.app.playback().seek(episode.progress_secs) {
                state = sought;
            }
        }
        if let Some(native) = self.app.playback().native() {
            let rate = self
                .podcasts
                .get_default_playback_rate()
                .await
                .unwrap_or(1.0);
            let _ = native.dsp.request_playback_rate(f64::from(rate));
        }
        self.refresh_remote_snapshot().await;
        Ok(state)
    }

    /// Saves the current observed podcast position and awaits its durable write.
    pub async fn flush_podcast_progress(&self) -> CoreResult<()> {
        self.app.playback().capture_podcast_progress(false);
        self.podcast_progress.flush().await
    }

    fn watch_ncm_listening_sync(&self) {
        let mut slot = self.scrobble_watch.lock();
        if slot.is_some() {
            return;
        }
        let weak = self.weak.clone();
        *slot = Some(tokio::spawn(async move {
            struct ActiveScrobble {
                session_key: String,
                track_id: String,
                title: String,
                artist: String,
                duration_secs: u64,
                last_pos: f64,
                accrued_secs: f64,
                reported: bool,
            }
            let mut active: Option<ActiveScrobble> = None;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let Some(rt) = weak.upgrade() else { break };
                if rt.metadata_stopped.load(Ordering::Acquire) {
                    break;
                }
                let enabled = rt.app.settings().snapshot().ncm_listening_sync_enabled;
                if !enabled {
                    active = None;
                    continue;
                }
                let Some(state) = rt.app.playback().try_snapshot() else {
                    continue;
                };
                let cur_ncm = state
                    .window
                    .as_ref()
                    .and_then(|w| w.current.as_ref())
                    .and_then(|entry| {
                        let snap = entry
                            .snapshot_json
                            .as_deref()
                            .and_then(|s| serde_json::from_str::<Value>(s).ok());
                        let ncm_id = snap
                            .as_ref()
                            .and_then(|v| {
                                v.get("ncmSongId")
                                    .and_then(|id| id.as_i64().or_else(|| id.as_str()?.parse().ok()))
                            })
                            .or_else(|| {
                                entry
                                    .track
                                    .as_ref()
                                    .and_then(|t| t.source_track_id.as_deref()?.parse::<i64>().ok())
                            })?;
                        if ncm_id <= 0 {
                            return None;
                        }
                        let title = snap
                            .as_ref()
                            .and_then(|v| v["title"].as_str().map(ToOwned::to_owned))
                            .or_else(|| entry.track.as_ref().map(|t| t.title.clone()))
                            .unwrap_or_default();
                        let artist = snap
                            .as_ref()
                            .and_then(|v| v["artist"].as_str().map(ToOwned::to_owned))
                            .or_else(|| entry.track.as_ref().map(|t| t.artist.clone()))
                            .unwrap_or_default();
                        let dur = snap
                            .as_ref()
                            .and_then(|v| v["duration"].as_f64())
                            .or_else(|| entry.track.as_ref().map(|t| t.duration))
                            .unwrap_or(state.clock.duration)
                            .max(0.0) as u64;
                        Some((
                            format!("{}:{}", entry.entry_id, ncm_id),
                            ncm_id.to_string(),
                            title,
                            artist,
                            dur,
                        ))
                    });

                let cur_pos = state.clock.position.max(0.0);
                let playing = state.clock.state == PlaybackTransportState::Playing;
                let ended = state.clock.state == PlaybackTransportState::Ended;

                let should_flush = match (&active, &cur_ncm) {
                    (Some(a), Some((skey, _, _, _, _))) => &a.session_key != skey || ended,
                    (Some(_), None) => true,
                    _ => false,
                };
                if should_flush && let Some(prev) = active.take() {
                    if !prev.reported && prev.accrued_secs >= 10.0 {
                        Self::dispatch_scrobble_report(
                            &rt,
                            prev.session_key,
                            prev.track_id,
                            prev.title,
                            prev.artist,
                            prev.accrued_secs.floor() as u64,
                            prev.duration_secs,
                        )
                        .await;
                    }
                }
                if let Some((skey, ncm_id, title, artist, dur)) = cur_ncm {
                    let a = active.get_or_insert_with(|| ActiveScrobble {
                        session_key: skey,
                        track_id: ncm_id,
                        title,
                        artist,
                        duration_secs: dur,
                        last_pos: cur_pos,
                        accrued_secs: 0.0,
                        reported: false,
                    });
                    if playing {
                        let delta = cur_pos - a.last_pos;
                        if delta > 0.0 && delta <= 5.0 {
                            a.accrued_secs += delta;
                        }
                    }
                    a.last_pos = cur_pos;
                    if !a.reported
                        && a.duration_secs > 0
                        && a.accrued_secs >= (a.duration_secs as f64 * 0.5).max(10.0).min(240.0)
                    {
                        a.reported = true;
                        Self::dispatch_scrobble_report(
                            &rt,
                            a.session_key.clone(),
                            a.track_id.clone(),
                            a.title.clone(),
                            a.artist.clone(),
                            a.accrued_secs.floor() as u64,
                            a.duration_secs,
                        )
                        .await;
                    }
                }
            }
        }));
    }

    async fn dispatch_scrobble_report(
        rt: &Arc<Self>,
        session_key: String,
        track_id: String,
        title: String,
        artist: String,
        played_seconds: u64,
        duration_seconds: u64,
    ) {
        let Ok(auth) = rt
            .plugin_manager
            .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "checkLogin", &[], None)
            .await
        else {
            return;
        };
        if auth["loggedIn"] != true {
            rt.scrobble_status.write().last_error = Some(
                crate::i18n::pick(
                    rt.app.resolved_locale(),
                    "请先登录网易云音乐，登录后播放的歌曲会自动同步。",
                    "Please sign in to NetEase Cloud Music first; played tracks sync automatically.",
                )
                .into(),
            );
            return;
        }
        let account_id = auth["profile"]["userId"].as_i64().unwrap_or(0);
        if account_id <= 0 {
            return;
        }
        let input = NcmListeningReportInput {
            session_key,
            track_id,
            source_id: "0".into(),
            source_type: "song".into(),
            played_seconds,
            duration_seconds,
            end_action: None,
            bitrate: None,
        };
        match rt
            .report_ncm_listening(input, account_id, &title, &artist, None)
            .await
        {
            Ok(outcome) if outcome.accepted => {
                let mut g = rt.scrobble_status.write();
                g.last_submitted_title = Some(title);
                g.last_submitted_seconds = Some(played_seconds);
                g.last_error = None;
            }
            Ok(_) => {}
            Err(e) => {
                rt.scrobble_status.write().last_error = Some(e.to_string());
            }
        }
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

    /// Persists enable/disable state for `plugin_id` in `plugin-states.json`,
    /// starts or stops its sandboxed runtime (for ALL plugin types), and refreshes discovery.
    pub async fn set_plugin_enabled(&self, plugin_id: &str, enabled: bool) -> CoreResult<()> {
        self.set_plugin_enabled_and_sync(plugin_id, enabled)
            .await
            .map(|_| ())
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
        req: TrackLyricsRequest,
        provider_hint: Option<(&str, &str, Value)>,
        force_provider_lookup: bool,
    ) -> ResolvedTrackLyricsSession {
        let mut prepared=self.app.lyrics().prepare_track_lyrics(&req,None);
        let local=twilight_media::lyrics::resolve_lyrics_with_sources(prepared.input.clone());
        if !prepared.manual_only() && (force_provider_lookup || local.lyrics.is_none())
            &&req.provider_lyrics.is_none()&&let Some((plugin,provider,track))=provider_hint{
            match self.plugin_manager.invoke_provider(plugin,provider,"getLyrics",&[track],None).await{
                Ok(v)=>{prepared.input.provider_lyrics=non_empty_str(&v["lyrics"]);
                    prepared.input.provider_word_lyrics=non_empty_str(&v["wordLyrics"]);
                    prepared.input.provider_translation=non_empty_str(&v["translatedLyrics"]);}
                Err(err)=>{prepared.input.provider_failed=true;warn!("provider lyrics fallback failed for {plugin}/{provider}: {err}");}
            }
        }
        prepared.finish()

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

    /// Launches/reuses the unified [`SandboxedPluginInstance`] owned by `plugin_manager`
    /// and invokes its `onExperienceAction` callback.
    pub async fn dispatch_experience_action(
        &self,
        plugin_id: &str,
        event: &ExperienceActionEvent,
    ) -> CoreResult<Value> {
        Ok(self
            .plugin_manager
            .dispatch_experience_action(plugin_id, event)
            .await?)
    }

    /// Invokes a command registered by `plugin_id` (`commands.register` / `ui.onCommand`)
    /// on the unified `plugin_manager` runtime instance.
    pub async fn invoke_plugin_command(
        &self,
        plugin_id: &str,
        command_id: &str,
        args: &[Value],
    ) -> CoreResult<Value> {
        Ok(self
            .plugin_manager
            .invoke_command(plugin_id, command_id, args)
            .await?)
    }

    /// Invokes `twilight.experience.onRequest` handlers on the unified `plugin_manager` runtime instance.
    pub async fn invoke_experience_request(
        &self,
        plugin_id: &str,
        request: &Value,
    ) -> CoreResult<Value> {
        Ok(self
            .plugin_manager
            .invoke_experience_request(plugin_id, request)
            .await?)
    }

    // =========================================================================
    // 4. Bridge, SyncGroup, DLNA/Chromecast Cast & LAN Remote Control
    // =========================================================================

    /// Switches active audio zone back to local output (disconnecting Bridge/SyncGroup/Cast transports).
    pub async fn switch_to_local_zone(
        &self,
        output_config: Option<OutputConfig>,
    ) -> CoreResult<ActiveAudioZone> {
        self.zones.next_cast_intent();
        let _cast=self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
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
        self.zones.next_cast_intent();
        let _cast=self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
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
        self.zones.desktop_bridge.remember(uri.clone(),if facts.device_name.is_empty(){peer_name.clone()}else{format!("{peer_name} · {}",facts.device_name)});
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

        self.zones.next_cast_intent();
        let _cast=self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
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
        self.zones.next_cast_intent();
        let _cast=self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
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
        self.zones.next_cast_intent();
        let _cast=self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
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
        let locale = self.app.resolved_locale();
        if self.zones.cast_lease.lock().is_some(){
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "请先停止投送，再替换媒体服务器",
                    "Stop casting before replacing the media server",
                )
                .into(),
            ));
        }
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
            config.static_root = self
                .config
                .remote_static_root
                .clone()
                .or_else(resolve_default_remote_static_root);
        }

        let mut server = RemoteHttpServer::start(config).await?;
        let local_addr = server.local_addr();

        let rt_cmd = Arc::clone(self);
        server.set_command_handler(Arc::new(move |cmd| {
            let rt = Arc::clone(&rt_cmd);
            Box::pin(async move {
                rt.web_remote_command(cmd)
                    .await
                    .map_err(core_to_bridge_error)
            })
        }));

        let rt_browse = Arc::clone(self);
        server.set_browse_handler(Arc::new(move |req| {
            let rt = Arc::clone(&rt_browse);
            Box::pin(async move {
                tokio::task::spawn_blocking(move||rt.handle_remote_browse(req).map_err(core_to_bridge_error))
                    .await.map_err(|e|BridgeError::Protocol(e.to_string()))?
            })
        }));

        let rt_rpc = Arc::clone(self);
        let rpc_handler: RemoteCoreRpcHandler = Arc::new(move |body, principal, encrypted| {
            let rt = Arc::clone(&rt_rpc);
            Box::pin(async move {
                rt.handle_remote_core_rpc(body, principal, encrypted)
                    .await
                    .map_err(core_to_bridge_error)
            })
        });
        server.set_core_rpc_handler(rpc_handler);
        let weak = Arc::downgrade(self);
        server.set_revoke_handler(Arc::new(move |owner| {
            if let Some(rt) = weak.upgrade() {
                tokio::spawn(async move {
                    let mut plugins=rt.remote_plugins.lock().await;
                    if let Some(owner)=owner.as_deref(){plugins.disconnect(owner)}else{plugins.clear()}
                    drop(plugins);
                    let mut dsp=rt.remote_dsp.lock().await;
                    if let Some(owner)=owner.as_deref(){dsp.disconnect(owner)}else{dsp.clear()}
                });
            }
        }));
        remote_bridge::protocol::configure_capabilities(&server);

        {
            let mut slot = self.zones.remote_server.lock().await;
            if self.zones.cast_lease.lock().is_some(){
                drop(slot);
                server.shutdown().await;
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "媒体服务已在投送中",
                        "Media server is already casting",
                    )
                    .into(),
                ));
            }
            if let Some(mut old) = slot.take() {
                old.shutdown().await;
            }
            *slot = Some(server);
        }
        self.sync_remote_discovery_advertiser().await;
        self.refresh_remote_snapshot().await;
        self.broadcast_core_state().await;
        Ok(local_addr)
    }

    pub async fn remote_listener_snapshot(&self) -> Option<RemoteListenerSnapshot> {
        let slot = self.zones.remote_server.lock().await;
        let srv = slot.as_ref()?;
        let (name, mode, clients) = srv.status();
        let full_control = mode == twilight_bridge::RemoteServerMode::Full;
        let addr = srv.local_addr();
        let urls = if full_control {
            build_remote_urls(addr)
        } else {
            Vec::new()
        };
        let qr_data_uri = urls
            .first()
            .and_then(|primary| build_remote_qr_data_uri(primary));
        let discovery_status = self.zones.discovery_status.read().clone();
        let discovery_error = self.zones.discovery_error.read().clone();
        Some(RemoteListenerSnapshot {
            paired:srv.is_paired(),
            address: addr,
            name,
            full_control,
            clients,
            pin: srv.pin(),
            pending: srv.pairing().pending_requests(),
            trusted: srv.pairing().trusted_devices(),
            urls,
            qr_data_uri,
            discovery_status,
            discovery_error,
            server_id: srv.server_id(),
            tls_fingerprint: srv.tls_fingerprint(),
        })
    }

    pub async fn stop_remote_server(&self) {
        self.remote_views.lock().clear();
        self.remote_plugins.lock().await.clear();
        self.remote_dsp.lock().await.clear();
        if let Some(mut adv) = self.zones.discovery_advertiser.lock().await.take() {
            adv.stop();
        }
        let mut slot = self.zones.remote_server.lock().await;
        // Disabling the control server must not interrupt an active renderer's
        // media Range requests. Keep only its media surface until Cast stops.
        if self.zones.cast_lease.lock().is_some() && let Some(srv)=slot.as_ref(){srv.apply_mode(twilight_bridge::RemoteServerMode::MediaOnly);}
        else if let Some(mut server) = slot.take() {server.shutdown().await;}
        *self.zones.discovery_status.write() =
            crate::i18n::pick(self.app.resolved_locale(), "未启动", "Not started").to_string();
        *self.zones.discovery_error.write() = None;
    }

    pub fn configured_desktop_remote(&self) -> bool {
        let settings = self.app.settings().snapshot();
        settings.remote_control_enabled && settings.remote_control_native_opt_in
    }

    pub fn desktop_remote_error(&self) -> Option<String> {
        self.zones.desktop_remote_error.read().clone()
    }

    fn describe_desktop_remote_error(&self, err: &CoreError) -> String {
        match err {
            CoreError::Bridge(twilight_bridge::BridgeError::Io(io))
                if io.kind() == std::io::ErrorKind::AddrInUse =>
            {
                let port = self.app.settings().snapshot().remote_control_port;
                match self.app.resolved_locale() {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("端口 {port} 已被占用，远控未启动。释放端口后重试。")
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Port {port} is already in use; remote control did not start. Free the port and retry.")
                    }
                }
            }
            CoreError::Conflict(message) => message.clone(),
            _ => err.to_string(),
        }
    }

    async fn ensure_desktop_remote(self: &Arc<Self>) -> CoreResult<RemoteEnsureAction> {
        let existing_mode = {
            let slot = self.zones.remote_server.lock().await;
            slot.as_ref().map(|srv| {
                let (_, mode, _) = srv.status();
                (mode, srv.tls_fingerprint().is_some())
            })
        };
        if let Some((mode, has_tls)) = existing_mode {
            if mode == twilight_bridge::RemoteServerMode::Full && has_tls {
                return Ok(RemoteEnsureAction::AlreadyFull);
            }
            if has_tls {
                {
                    let slot = self.zones.remote_server.lock().await;
                    if let Some(ref srv) = *slot {
                        srv.apply_mode(twilight_bridge::RemoteServerMode::Full);
                    }
                }
                self.sync_remote_discovery_advertiser().await;
                self.refresh_remote_snapshot().await;
                self.broadcast_core_state().await;
                return Ok(RemoteEnsureAction::PromotedFromMediaOnly);
            }
            // Never silently upgrade a non-TLS MediaOnly listener to plaintext `approval-v1`:
            // cleanly restart it with desktop TLS identity so `approval-v2` is strictly preserved.
            let restart_addr = {
                let mut slot = self.zones.remote_server.lock().await;
                if let Some(mut old) = slot.take() {
                    let addr = old.local_addr();
                    old.shutdown().await;
                    Some(addr)
                } else {
                    None
                }
            };
            let tls = twilight_bridge::RemoteTlsIdentity::load_or_generate(
                &self.app.paths().data_dir.join("remote-tls.json"),
                &self.config.remote_server_name,
            )?;
            let bind_addr = restart_addr.unwrap_or_else(|| {
                (
                    self.config.desktop_remote_bind_ip,
                    self.app.settings().snapshot().remote_control_port,
                )
                    .into()
            });
            self.start_remote_server(RemoteHttpServerConfig {
                bind_addr,
                server_name: self.config.remote_server_name.clone(),
                mode: twilight_bridge::RemoteServerMode::Full,
                tls: Some(tls),
                trust_store_path: None,
                static_root: None,
                initial_pin: None,
            })
            .await?;
            return Ok(RemoteEnsureAction::PromotedFromMediaOnly);
        }
        let tls = twilight_bridge::RemoteTlsIdentity::load_or_generate(
            &self.app.paths().data_dir.join("remote-tls.json"),
            &self.config.remote_server_name,
        )?;
        self.start_remote_server(RemoteHttpServerConfig {
            bind_addr: (
                self.config.desktop_remote_bind_ip,
                self.app.settings().snapshot().remote_control_port,
            )
                .into(),
            server_name: self.config.remote_server_name.clone(),
            mode: twilight_bridge::RemoteServerMode::Full,
            tls: Some(tls),
            trust_store_path: None,
            static_root: None,
            initial_pin: None,
        })
        .await?;
        Ok(RemoteEnsureAction::StartedFresh)
    }

    /// Start only after an explicit opt-in made in this native profile.
    /// Bind failures are status for the Remote page, not failures of the music player.
    pub async fn restore_configured_remote(self: &Arc<Self>) {
        let _lane = self.zones.desktop_remote_lane.lock().await;
        if self.configured_desktop_remote() {
            let result = self.ensure_desktop_remote().await;
            *self.zones.desktop_remote_error.write() = result
                .as_ref()
                .err()
                .map(|e| self.describe_desktop_remote_error(e));
        }
    }

    pub async fn set_desktop_remote_enabled(self: &Arc<Self>, enabled: bool) -> CoreResult<()> {
        let _lane = self.zones.desktop_remote_lane.lock().await;
        let result = async {
            let action = if enabled {
                self.ensure_desktop_remote().await?
            } else {
                let cast_active = matches!(
                    self.zones.active_zone(),
                    ActiveAudioZone::Dlna { .. } | ActiveAudioZone::Chromecast { .. }
                );
                if self
                    .remote_listener_snapshot()
                    .await
                    .is_some_and(|s| s.full_control)
                {
                    if cast_active {
                        if let Some(ref srv) = *self.zones.remote_server.lock().await {
                            srv.apply_mode(twilight_bridge::RemoteServerMode::MediaOnly);
                        }
                        self.sync_remote_discovery_advertiser().await;
                    } else {
                        self.stop_remote_server().await;
                    }
                }
                RemoteEnsureAction::AlreadyFull
            };
            if let Err(error) = self.app.settings().update(|s| {
                s.remote_control_enabled = enabled;
                s.remote_control_native_opt_in = enabled;
            }) {
                match action {
                    RemoteEnsureAction::StartedFresh => self.stop_remote_server().await,
                    RemoteEnsureAction::PromotedFromMediaOnly => {
                        if let Some(ref srv) = *self.zones.remote_server.lock().await {
                            srv.apply_mode(twilight_bridge::RemoteServerMode::MediaOnly);
                        }
                        self.sync_remote_discovery_advertiser().await;
                    }
                    RemoteEnsureAction::AlreadyFull => {}
                }
                return Err(CoreError::Conflict(match (self.app.resolved_locale(), enabled) {
                    (crate::i18n::AppLocale::ZhCn, true) => format!("无法保存远控授权：{error}"),
                    (crate::i18n::AppLocale::EnUs, true) => {
                        format!("Failed to save remote control authorization: {error}")
                    }
                    (crate::i18n::AppLocale::ZhCn, false) => {
                        format!("远控已停止，但无法保存关闭设置，重启可能再次开启：{error}")
                    }
                    (crate::i18n::AppLocale::EnUs, false) => {
                        format!("Remote control stopped, but failed to save disabled setting; it may turn back on after restart: {error}")
                    }
                }));
            }
            Ok(())
        }
        .await;
        *self.zones.desktop_remote_error.write() = result
            .as_ref()
            .err()
            .map(|e| self.describe_desktop_remote_error(e));
        result
    }

    pub async fn rotate_remote_pin(&self) -> CoreResult<()> {
        let slot = self.zones.remote_server.lock().await;
        let server = slot
            .as_ref()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        self.app.resolved_locale(),
                        "远控服务未启动",
                        "Remote control service is not started",
                    )
                    .into(),
                )
            })?;
        server.rotate_pin()?;
        self.remote_views.lock().clear();
        Ok(())
    }

    /// Executes a [`PlayerRemoteCommand`] across [`PlaybackCoordinator`] + active Cast zone.
    pub async fn execute_remote_command(&self, cmd: PlayerRemoteCommand) -> CoreResult<()> {
        if self.managed_cast_transport(&cmd).await?{self.refresh_remote_snapshot().await;return Ok(())}
        let runtime=self.weak.upgrade().ok_or_else(||CoreError::Conflict("Core 已关闭".into()))?;
        let native=cmd.clone();
        let applied=tokio::task::spawn_blocking(move||runtime.execute_remote_native_command(native)).await.map_err(|e|CoreError::Conflict(e.to_string()))??;
        match cmd {
            PlayerRemoteCommand::Play=>{if let ActiveAudioZone::Dlna{ref device}=self.zones.active_zone(){let _=self.zones.dlna.play(device).await;}else if let Some(ref cast)=*self.zones.chromecast.lock().await{let _=cast.play().await;}},
            PlayerRemoteCommand::Pause=>{if let ActiveAudioZone::Dlna{ref device}=self.zones.active_zone(){let _=self.zones.dlna.pause(device).await;}else if let Some(ref cast)=*self.zones.chromecast.lock().await{let _=cast.pause().await;}},
            PlayerRemoteCommand::Seek{position_seconds}=>{if let ActiveAudioZone::Dlna{ref device}=self.zones.active_zone(){let _=self.zones.dlna.seek(device,position_seconds).await;}else if let Some(ref cast)=*self.zones.chromecast.lock().await{let _=cast.seek(position_seconds).await;}},
            PlayerRemoteCommand::SetVolume{..}=>{let volume=applied.unwrap();if let ActiveAudioZone::Dlna{ref device}=self.zones.active_zone(){let _=self.zones.dlna.set_volume(device,volume).await;}else if let Some(ref cast)=*self.zones.chromecast.lock().await{let _=cast.set_volume(volume).await;}},
            _=>{}
        }
        self.refresh_remote_snapshot().await;
        Ok(())
    }
    fn execute_remote_native_command(&self,cmd:PlayerRemoteCommand)->CoreResult<Option<f64>>{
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
            }
            PlayerRemoteCommand::Pause => {
                self.app.playback().pause()?;
            }
            PlayerRemoteCommand::Previous => {
                self.app.playback().previous(true)?;
            }
            PlayerRemoteCommand::Next => {
                self.app.playback().next(true)?;
            }
            PlayerRemoteCommand::Seek { position_seconds } => {
                self.app.playback().seek(position_seconds)?;
            }
            PlayerRemoteCommand::SetVolume { volume } => {
                let applied = self.app.playback().set_volume(volume)?;
                return Ok(Some(applied));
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
                    .ok_or_else(|| CoreError::NotFound("track_not_found".into()))?;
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
                    .ok_or_else(|| CoreError::NotFound("track_not_found".into()))?;
                self.app.playback().enqueue_items(
                    &[QueueInsertItem {
                        track_id: id,
                        snapshot_json: None,
                    }],
                    false,
                )?;
            }
            PlayerRemoteCommand::SetPlayMode { mode } => {
                let parsed = remote_bridge::parse_play_mode_wire_v2(&mode)?;
                self.app.playback().set_play_mode(parsed)?;
            }
        }
        Ok(None)
    }

    /// Pushes current playback + active zone state to connected LAN Remote SSE subscribers.
    pub async fn refresh_remote_snapshot(&self) {
        if self.zones.remote_server.lock().await.is_none(){return;}
        if let Ok(mut state)=self.remote_plugins.try_lock(){state.expire();}
        if let Ok(mut state)=self.remote_dsp.try_lock(){state.expire();}
        let state=self.app.playback().snapshot();
        let mut snap=remote_bridge::build_player_state_json_v2(&state,&self.zones.active_zone());
        snap["coverUrl"]=self.remote_artwork.preview(&state,self).await.into();
        if let Some(w)=&state.window{snap["queueRevision"]=self.web_queue_stamp.lock().publish(&w.queue.id,w.queue.revision).into();}
        if let Some(ref srv) = *self.zones.remote_server.lock().await {
            srv.update_snapshot(snap);
            if let Ok(snapshot) = self.remote_protocol_snapshot_async().await {
                srv.update_core_snapshot(snapshot);
            }
        }
    }

    fn handle_remote_browse(&self, req: RemoteBrowseRequest) -> CoreResult<Value> {
        self.browse_page(req,true)
    }

    async fn handle_remote_core_rpc(
        &self,
        body: Value,
        principal: Option<String>,
        encrypted: bool,
    ) -> CoreResult<Value> {
        self.handle_remote_core_rpc_v2(body, principal, encrypted)
            .await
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
        self.remote_plugins.lock().await.clear();
        self.remote_dsp.lock().await.clear();
        self.zones.next_cast_intent();
        let _cast=self.zones.cast_lane.lock().await;
        self.zones.release_remote_zone_transports().await?;
        self.app.prepare_shutdown()?;
        self.app.playback().capture_podcast_progress(true);
        if let Err(error) = self.podcast_progress.flush().await {
            self.podcast_progress.resume();
            return Err(error);
        }
        self.metadata_stopped.store(true, Ordering::Release);
        if let Some(task)=self.discovery_station_task.lock().take(){task.abort();}
        self.artwork.shutdown();
        if let Some(service)=self.provider_browse.lock().await.take(){service.shutdown().await;}
        if let Some(service)=self.movie_lookup.lock().await.take(){service.shutdown().await;}
        let _ = self.podcast_shutdown.send(true);
        let tasks = [
            self.podcast_scheduler.lock().take(),
            self.scrobble_watch.lock().take(),
        ];
        for task in tasks.into_iter().flatten() {
            task.abort();
            let _ = task.await;
        }
        self.downloads.shutdown().await;
        let observer = self.metadata_watch.lock().take();
        if let Some(observer) = observer {
            observer.abort();
            let _ = observer.await;
        }
        if let Some(owner) = self.requested_metadata.lock().await.take() {
            owner.realm.shutdown().await;
        }
        if let Some(mut adv) = self.zones.discovery_advertiser.lock().await.take() {
            adv.stop();
        }
        if let Some(mut srv) = self.zones.remote_server.lock().await.take() {
            srv.shutdown().await;
        }
        let mut save_error=None;
        let decks:Vec<_>=self.zones.independent_decks.lock().drain().collect();
        for (id,mut deck) in decks{
            let state=deck.snapshot();let _=deck.stop().await;
            let volume=self.zones.zone_sessions.read().zones.iter().find(|z|z.id==id).map(|z|z.volume);
            if let Some(vol)=volume && let Err(e)=self.save_deck_position(&id,state.index,state.position,false,vol){save_error.get_or_insert(e);}
        }
        let grouped:Vec<_>=self.zones.sync_group_runtime.read().keys().cloned().collect();
        for id in grouped{if let Err(e)=self.persist_group_cursor(&id){save_error.get_or_insert(e);}}
        // Keep the sockets alive until each running group has sent its stop request.
        {
            let mut engines = self.zones.sync_group_engines.lock().await;
            for (_, mut engine) in engines.drain() {
                let _ = engine.pause().await;
            }
        }
        {
            let mut senders = self.zones.zone_senders.lock().await;
            for (_, sender) in senders.drain() {
                sender.close_session().await;
            }
        }
        self.zones.bridge_host.lock().await.shutdown().await;

        self.plugin_manager.shutdown_all().await;
        let _ = self.app.playback().set_input_provider(None);
        self.app.finish_shutdown();
        save_error.map_or(Ok(()),Err)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RemoteEnsureAction {
    AlreadyFull,
    PromotedFromMediaOnly,
    StartedFresh,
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
    remote_bridge::build_player_state_json_v2(state, &ActiveAudioZone::Local)
}

fn core_to_bridge_error(err: CoreError) -> BridgeError {
    match err {
        CoreError::Bridge(b) => b,
        CoreError::InvalidArgument(m) => BridgeError::InvalidArgument(m),
        CoreError::NotFound(m) => BridgeError::NotFound(m),
        CoreError::Conflict(m) => BridgeError::Conflict(m),
        other => BridgeError::Protocol(other.to_string()),
    }
}

/// Match the Electron page: ignore very short progress and restart episodes at 95%.
fn podcast_page_start_position(progress: f64, duration: f64) -> f64 {
    if progress.is_finite() && progress >= 5.0 && (duration <= 0.0 || progress < duration * 0.95) {
        progress
    } else {
        0.0
    }
}

#[cfg(test)]
mod podcast_page_resume_tests {
    use super::podcast_page_start_position;

    #[test]
    fn honors_exact_resume_boundaries_and_fractional_duration() {
        for (progress, duration, start) in [
            (4.999, 20.0, 0.0),
            (5.0, 20.0, 5.0),
            (18.999, 20.0, 18.999),
            (19.0, 20.0, 0.0),
            (19.0, 20.5, 19.0),
            (25.0, 0.0, 25.0),
            (f64::NAN, 20.0, 0.0),
        ] {
            assert_eq!(podcast_page_start_position(progress, duration), start);
        }
    }
}

pub(crate) fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[path="people_search.rs"] mod people_search;
#[path="home_playback.rs"] mod home_playback;
