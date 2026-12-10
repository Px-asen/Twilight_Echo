//! Network music sources, stream caching, remote metadata enrichment,
//! live radio stations, and podcast subscriptions.

pub mod adapters;
pub mod cache;
pub mod error;
pub mod manager;
pub mod metadata;
pub mod opra;
pub mod podcasts;
pub mod radio;
pub mod store;
pub mod types;
pub mod vault;

use serde::{Deserialize, Serialize};
use url::Url;

pub use adapters::{
    AdapterRegistry, NetworkByteStream, NetworkSourceAdapter, NetworkSourceSession,
};
pub use cache::NetworkCache;
pub use error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
pub use manager::{NetworkEnrichReport, NetworkScanReport, NetworkSourcesManager};
pub use metadata::{
    MAX_COVER_ART_BYTES, NETWORK_METADATA_HEAD_BYTES, NETWORK_METADATA_MAX_HEAD_BYTES,
    NETWORK_METADATA_TAIL_BYTES, enrich_network_entry, extract_network_entry_cover,
};
pub use podcasts::{
    MAX_PODCAST_EPISODES_PER_FEED, MAX_PODCAST_FEED_XML_BYTES, MAX_PODCAST_SUBSCRIPTIONS,
    MAX_PODCAST_SUBSCRIPTIONS_FILE_BYTES, PODCAST_REFRESH_CONCURRENCY,
    PODCAST_REFRESH_INTERVAL_SECS, ParsedPodcastEpisode, ParsedPodcastFeed, PodcastEpisode,
    PodcastRefreshReport, PodcastService, PodcastSubscription, PodcastSubscriptionsDocument,
    build_podcast_track_id, parse_podcast_duration, parse_podcast_feed, spawn_refresh_scheduler,
};
pub use radio::{
    MAX_PLAYLIST_IMPORT_BYTES, MAX_PLAYLIST_IMPORT_ENTRIES, MAX_RADIO_STATIONS,
    MAX_RADIO_STATIONS_FILE_BYTES, RadioBrowserClient, RadioBrowserStation, RadioService,
    RadioStation, RadioStationInput, RadioStationsDocument, parse_radio_playlist,
};
pub use store::{NetworkLibraryStore, NetworkProfileLibrary, NetworkProfileStore};
pub use types::{
    AUDIO_EXTENSIONS, MAX_BOOKMARKS, MAX_ENCRYPTED_CREDENTIAL_BYTES, MAX_NETWORK_LIBRARY_BYTES,
    MAX_NETWORK_PROFILES, MAX_NETWORK_PROFILES_FILE_BYTES, MAX_REMOTE_PATH_BYTES,
    NETWORK_SCAN_LIMITS, NetworkAuth, NetworkCredentialKind, NetworkCredentialRef, NetworkEntry,
    NetworkEntryKind, NetworkEntryMetadata, NetworkPlaybackMode, NetworkPlaybackPlan,
    NetworkProtocol, NetworkScanLimits, NetworkSourceOptions, NetworkSourceProfile,
    NetworkSourceProfileInput, NetworkSourceProfileSummary, WebdavScheme, build_network_entry_id,
    extension_lower, infer_entry_kind, infer_mime_type_from_name, is_supported_audio_extension,
    join_remote_path, normalize_remote_path, parent_remote_path, redact_profile,
};
pub use vault::{
    CredentialCodec, DefaultVaultCodec, InMemoryVaultCodec, MachineKeyIdentity,
    SecureStorageBackend, SecureValueEnvelope, is_sensitive_storage_key,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NetworkSourceKind {
    Subsonic,
    Navidrome,
    Jellyfin,
    WebDav,
    TwilightServer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkSourceEndpoint {
    pub kind: NetworkSourceKind,
    pub base_url: Url,
}
