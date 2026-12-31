//! Unified thread-safe [`TwilightRuntime`] hub integrating [`AppCore`]
//! (`twilight-db`, `twilight-media`, `twilight-theme`, `tae`) with:
//! - `twilight-network` (`NetworkSourcesManager`, `RadioService`, `RadioBrowserClient`,
//!   `PodcastService`, custom `tae::InputProvider` / `tae::SeekableInputStream`)
//! - `twilight-plugins` (`PluginManager`, `PureRustNcmGateway`, `CoreNcmListeningSync`,
//!   `NcmSongCache`, `CoreNcmCloudTransferService`, `HostServices`, `DeclarativeExperienceHost`)
//! - `twilight-bridge` (`BridgeSender`, `GroupCatalog`, `SyncGroupEngine`, `DlnaClient`,
//!   `ChromecastClient`, `RemoteHttpServer`)

mod bootstrap;
pub(crate) mod decoder;
mod experience_host;
mod host_services;
mod listening_sync;
mod network_input;
mod network_playback;
mod plugin_requests;
mod radio_podcasts;
mod remote_commands;
mod remote_server;
mod shutdown;
mod unified_search;
mod zone_outputs;

pub use experience_host::{
    DeclarativeExperienceHost, RecordedHostEvent, RecordedOverlayNotification,
    StoredExperienceSchema,
};
pub use listening_sync::ListeningSyncLiveStatus;
use network_input::{LocalFileSeekableStream, network_entry_cache_key};
pub use network_input::{
    TWILIGHT_NETWORK_URI_SCHEME, build_network_entry_uri, parse_network_entry_uri,
};
pub use network_playback::NetworkPageTransport;
pub use remote_server::RemoteListenerSnapshot;
pub use unified_search::{
    UnifiedPodcastSearchHit, UnifiedProviderSearchHit, UnifiedSearchOptions, UnifiedSearchResults,
};
pub use zone_outputs::ActiveAudioZone;

#[path = "ncm_listening.rs"]
mod ncm_listening;
#[path = "ncm_track_id.rs"]
mod ncm_track_id;
#[path = "playing_sources.rs"]
mod playing_sources;
pub use playing_sources::OnlineLyricCandidate;
#[path = "cover_art.rs"]
mod cover_art;
#[path = "current_favorite.rs"]
mod current_favorite;
#[path = "podcast_progress.rs"]
pub(crate) mod podcast_progress;
pub use cover_art::{ArtworkBroker, ArtworkSize, CollectionCover};
#[path = "provider_audio.rs"]
pub(crate) mod provider_audio;
#[path = "streaming_discovery.rs"]
mod streaming_discovery;
pub use streaming_discovery::{
    DashboardFeed, DiscoveryContext, DiscoveryKind, DiscoveryListing, HomeFeed,
};
#[path = "cloud_drive.rs"]
pub mod cloud_drive;
#[path = "provider_library.rs"]
mod provider_library;
pub use provider_library::{NcmShelf, NcmSongs, ProviderLibrary, RecentViewOptions};
pub(crate) use provider_library::apply_saved_order;
#[path = "desktop_output_bridge.rs"]
pub mod desktop_bridge;
#[path = "provider_browse.rs"]
mod provider_browse;
pub use provider_browse::{
    BrowseCommand, BrowseMenuInfo, BrowseReceipt, BrowseSelection, ProviderBrowse,
    ProviderBrowseRows, ProviderBrowseWindow,
};
#[path = "cast_media.rs"]
mod cast_media;
#[path = "cast_transport.rs"]
pub(crate) mod cast_transport;
#[path = "hub_zones.rs"]
pub mod hub_zones;
#[path = "provider_downloads.rs"]
pub mod provider_downloads;
pub use cast_transport::Command as CastTransportCommand;
pub use hub_zones::*;
#[path = "hub_plugins.rs"]
pub mod hub_plugins;
pub use hub_plugins::*;
#[path = "remote_bridge.rs"]
mod remote_bridge;
#[path = "remote_catalog.rs"]
mod remote_catalog;
pub use current_favorite::CurrentFavorite;
pub use remote_bridge::{
    build_remote_qr_data_uri, build_remote_urls, resolve_default_remote_static_root,
};
#[path = "album_metadata_policy.rs"]
mod album_metadata_policy;
#[path = "artist_profile_runtime.rs"]
pub mod artist_profile;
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
#[path = "home_playback.rs"]
mod home_playback;
#[path = "people_search.rs"]
mod people_search;
#[path = "rhine.rs"]
pub mod rhine;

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
    GroupCatalog, PlayerRemoteCommand, RemoteBrowseRequest, RemoteCoreRpcHandler, RemoteHttpServer,
    RemoteHttpServerConfig, SyncGroupDescriptor, SyncGroupEngine, SyncGroupEngineState,
    SyncGroupMemberOutput, bridge_capture_device,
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

/// A shell-owned, explicit sign-in dialog. Headless runtimes have no web authorization surface.
pub type OfficialSignIn = fn(
    tokio::sync::oneshot::Receiver<()>,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = std::result::Result<String, String>> + Send>,
>;
/// Configuration for constructing or bootstrapping a [`TwilightRuntime`].
#[derive(Clone)]
pub struct TwilightRuntimeConfig {
    #[cfg(feature = "provider-fixtures")]
    pub offline_bilibili_fixture: bool,
    #[cfg(feature = "provider-fixtures")]
    pub offline_ncm_media: Option<PathBuf>,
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
    pub zone_receiver_factory: Option<
        Arc<
            dyn Fn(
                    twilight_bridge::BridgeAudioFormat,
                )
                    -> twilight_bridge::BridgeResult<Arc<dyn twilight_bridge::BridgeReceiverSink>>
                + Send
                + Sync,
        >,
    >,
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
            #[cfg(feature = "provider-fixtures")]
            offline_bilibili_fixture: false,
            #[cfg(feature = "provider-fixtures")]
            offline_ncm_media: None,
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
            zone_receiver_factory: None,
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
    provider_audio: std::sync::OnceLock<Arc<provider_audio::Host>>,
    network_sources: Arc<NetworkSourcesManager>,
    library_store: NetworkLibraryStore,
    entries_cache: SyncRwLock<HashMap<String, NetworkEntry>>,
    io_runtime: Arc<IoRuntimeGuard>,
    decoder_host: std::sync::OnceLock<Arc<decoder::PluginDecoderHost>>,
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
    pub(crate) zones_store_path: PathBuf,
    pub(crate) zone_sessions: SyncRwLock<hub_zones::ZoneSessionsStore>,
    pub(crate) independent_decks: SyncMutex<HashMap<String, hub_zones::zone_deck::IndependentDeck>>,
    pub(crate) independent_lane: AsyncMutex<()>,
    pub(crate) group_lane: AsyncMutex<()>,
    pub(crate) zone_senders: AsyncMutex<HashMap<String, Arc<BridgeSender>>>,
    pub(crate) sync_group_runtime: SyncRwLock<HashMap<String, hub_zones::SyncGroupRuntimeMeta>>,
    pub(crate) sync_group_engines:
        AsyncMutex<HashMap<String, hub_zones::zone_transitions::GroupPlaybackRun>>,
    pub(crate) bridge_host: AsyncMutex<hub_zones::ExtendedBridgeHost>,
    pub(crate) cast_devices: SyncRwLock<Vec<CastDeviceInfo>>,
    cast_clock: SyncMutex<cast_transport::State>,
    cast_playback: std::sync::OnceLock<std::sync::Weak<crate::playback::PlaybackCoordinator>>,
    cast_lane: AsyncMutex<()>,
    cast_generation: tokio::sync::watch::Sender<u64>,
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

/// Top-level unified domain hub binding [`AppCore`] to `twilight-network`, `twilight-plugins`,
/// `twilight-bridge`, `tae`, `twilight-db`, `twilight-media`, and `twilight-theme`.
pub struct TwilightRuntime {
    cast_io: Arc<IoRuntimeGuard>,
    cast_jobs: std::sync::OnceLock<tokio::sync::mpsc::UnboundedSender<cast_transport::Job>>,
    cast_user_epoch: std::sync::atomic::AtomicU64,
    remote_views: parking_lot::Mutex<remote_catalog::Handles>,
    web_queue_stamp: parking_lot::Mutex<remote_catalog::WebQueueStamp>,
    remote_artwork: remote_catalog::ArtworkPreview,
    remote_rpc: parking_lot::Mutex<remote_bridge::protocol::State>,
    remote_plugins: AsyncMutex<remote_bridge::protocol::PluginState>,
    remote_dsp: AsyncMutex<remote_bridge::protocol::DspState>,
    weak: std::sync::Weak<Self>,
    requested_metadata: AsyncMutex<Option<requested_metadata::Owner>>,
    rhine_documents: Arc<SyncMutex<rhine::Documents>>,
    metadata_stopped: AtomicBool,
    discovery_station_task: SyncMutex<Option<tokio::task::JoinHandle<()>>>,
    metadata_watch: parking_lot::Mutex<Option<tokio::task::JoinHandle<()>>>,
    apple_identity: parking_lot::Mutex<requested_metadata::AppleWork>,
    podcast_scheduler: parking_lot::Mutex<Option<tokio::task::JoinHandle<()>>>,
    podcast_progress: Arc<podcast_progress::Observer>,
    podcast_shutdown: tokio::sync::watch::Sender<bool>,
    scrobble_watch: parking_lot::Mutex<Option<listening_sync::ScrobbleWatch>>,
    scrobble_status: SyncRwLock<ListeningSyncLiveStatus>,
    metadata_provider_epochs: SyncMutex<HashMap<String, u64>>,
    config: TwilightRuntimeConfig,
    app: Arc<AppCore>,
    network_sources: Arc<NetworkSourcesManager>,
    network_library_store: NetworkLibraryStore,
    artwork: Arc<ArtworkBroker>,
    network_input_provider: Arc<CoreNetworkInputProvider>,
    radio: RadioService,
    radio_browser: RadioBrowserClient,
    podcasts: PodcastService,
    http: ProxyAwareHttpClient,
    lyric_web: playing_sources::WebCache,
    current_favorite: current_favorite::Owner,
    provider_browse: AsyncMutex<Option<Arc<provider_browse::Service>>>,
    discovery_landing: SyncMutex<Option<streaming_discovery::DiscoveryLanding>>,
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
    /// Underlying [`AppCore`] orchestrator.
    pub fn app(&self) -> &Arc<AppCore> {
        &self.app
    }

    /// Multi-protocol network sources manager (WebDAV, FTP, FTPS, SFTP, SCP, SMB, NFS, DLNA).
    pub fn network_sources(&self) -> &Arc<NetworkSourcesManager> {
        &self.network_sources
    }

    pub fn artwork(&self) -> &Arc<ArtworkBroker> {
        &self.artwork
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

    /// Provider download task manager (`CoreDownloadsService`).
    pub fn downloads(&self) -> &Arc<provider_downloads::CoreDownloadsService> {
        &self.downloads
    }

    /// Declarative GPUI plugin experience store, notifications, and interactive sessions.
    pub fn experience_host(&self) -> &Arc<DeclarativeExperienceHost> {
        &self.experience_host
    }

    /// Active audio zone, SyncGroup, Cast, and LAN Remote manager.
    pub fn zones(&self) -> &Arc<ZoneRuntimeManager> {
        &self.zones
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

pub(crate) fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
