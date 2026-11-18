//! Strongly typed contracts mirroring `@twilight-echo/plugin-api` v1..v4 and host IPC DTOs.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const TWILIGHT_PLUGIN_API_VERSION: u32 = 4;
pub const QISHUI_PLUGIN_ID: &str = "com.twilightecho.provider.qishui";
pub const INTERNAL_NCM_PLUGIN_ID: &str = "com.twilightecho.provider.ncm";
pub const QQMUSIC_PLUGIN_ID: &str = "com.twilightecho.provider.qqmusic";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TwilightPluginType {
    Provider,
    Tool,
    Ui,
    Theme,
    Dsp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TwilightPluginPermission {
    #[serde(rename = "network")]
    Network,
    #[serde(rename = "filesystem:read")]
    FilesystemRead,
    #[serde(rename = "filesystem:write")]
    FilesystemWrite,
    #[serde(rename = "player:control")]
    PlayerControl,
    #[serde(rename = "player:observe")]
    PlayerObserve,
    #[serde(rename = "library:read")]
    LibraryRead,
    #[serde(rename = "library:write")]
    LibraryWrite,
    #[serde(rename = "settings")]
    Settings,
    #[serde(rename = "clipboard")]
    Clipboard,
    #[serde(rename = "ui:inject")]
    UiInject,
    #[serde(rename = "app:settings")]
    AppSettings,
    #[serde(rename = "plugins:manage")]
    PluginsManage,
    #[serde(rename = "dsp:native")]
    DspNative,
}

impl TwilightPluginPermission {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::FilesystemRead => "filesystem:read",
            Self::FilesystemWrite => "filesystem:write",
            Self::PlayerControl => "player:control",
            Self::PlayerObserve => "player:observe",
            Self::LibraryRead => "library:read",
            Self::LibraryWrite => "library:write",
            Self::Settings => "settings",
            Self::Clipboard => "clipboard",
            Self::UiInject => "ui:inject",
            Self::AppSettings => "app:settings",
            Self::PluginsManage => "plugins:manage",
            Self::DspNative => "dsp:native",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "network" => Some(Self::Network),
            "filesystem:read" => Some(Self::FilesystemRead),
            "filesystem:write" => Some(Self::FilesystemWrite),
            "player:control" => Some(Self::PlayerControl),
            "player:observe" => Some(Self::PlayerObserve),
            "library:read" => Some(Self::LibraryRead),
            "library:write" => Some(Self::LibraryWrite),
            "settings" => Some(Self::Settings),
            "clipboard" => Some(Self::Clipboard),
            "ui:inject" => Some(Self::UiInject),
            "app:settings" => Some(Self::AppSettings),
            "plugins:manage" => Some(Self::PluginsManage),
            "dsp:native" => Some(Self::DspNative),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginEnginesConstraint {
    pub twilight_echo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightAndroidPluginRuntime {
    pub api_version: u32,
    pub entry: String,
    pub permissions: Vec<String>,
    pub network_hosts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightPluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub license: String,
    #[serde(rename = "type")]
    pub plugin_type: Vec<TwilightPluginType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<BTreeMap<String, String>>,
    pub engines: PluginEnginesConstraint,
    pub api_version: u32,
    #[serde(default)]
    pub permissions: Vec<TwilightPluginPermission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contributes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_runtime: Option<TwilightAndroidPluginRuntime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_files: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TwilightPluginStatus {
    Installed,
    Enabled,
    Disabled,
    Invalid,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TwilightPluginSource {
    Directory,
    Tep,
    Bundled,
    Index,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightPluginStateRecord {
    pub enabled: bool,
    pub installed_at: String,
    pub updated_at: String,
    pub source: TwilightPluginSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_dsp_parameters: Option<BTreeMap<String, f64>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightPluginPaths {
    pub root: PathBuf,
    pub version_root: PathBuf,
    pub manifest_path: PathBuf,
    pub data_dir: PathBuf,
    pub log_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightPluginDescriptor {
    pub manifest: TwilightPluginManifest,
    pub status: TwilightPluginStatus,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_enabled: Option<bool>,
    pub built_in: bool,
    pub error: Option<String>,
    pub is_dsp: bool,
    pub source: String,
    pub installed_at: Option<String>,
    pub updated_at: Option<String>,
    pub paths: TwilightPluginPaths,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightPluginPublisherSignature {
    pub schema_version: u32,
    pub algorithm: String,
    pub key_id: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TwilightPluginSignatureStatus {
    Missing,
    Malformed,
    Unsupported,
    UnknownKey,
    RevokedKey,
    KeyNotYetValid,
    KeyExpired,
    InvalidKey,
    Invalid,
    Valid,
    TrustStoreError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TwilightPluginVerificationLevel {
    Official,
    PublisherSigned,
    IndexDeclared,
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightPluginVerification {
    pub level: TwilightPluginVerificationLevel,
    pub official: bool,
    pub official_source: bool,
    pub index_claimed: bool,
    pub signature_status: TwilightPluginSignatureStatus,
    pub key_id: Option<String>,
    pub publisher: Option<String>,
    pub key_fingerprint_sha256: Option<String>,
    pub revalidate_at: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TwilightPluginIndexInstallState {
    NotInstalled,
    Installed,
    UpdateAvailable,
    Incompatible,
    BuiltInBlocked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightPluginIndexEntry {
    #[serde(flatten)]
    pub manifest: TwilightPluginManifest,
    pub source_url: String,
    pub checksum_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher_signature: Option<TwilightPluginPublisherSignature>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified: Option<bool>,
    pub verification: TwilightPluginVerification,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_state: Option<TwilightPluginIndexInstallState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TwilightPluginIndexSourceKind {
    Official,
    Github,
    Custom,
    Bundled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TwilightPluginIndexLoadedFrom {
    Remote,
    Cache,
    Bundled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TwilightPluginIndexCacheFormat {
    #[serde(rename = "envelope-v1")]
    EnvelopeV1,
    #[serde(rename = "legacy")]
    Legacy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightPluginIndexStatus {
    pub source_url: String,
    pub configured_source_url: String,
    pub source_kind: TwilightPluginIndexSourceKind,
    pub loaded_from: TwilightPluginIndexLoadedFrom,
    pub last_fetched_at: Option<String>,
    pub expires_at: Option<String>,
    pub loaded_at: String,
    pub stale: bool,
    pub expired: bool,
    pub origin_verified: bool,
    pub official_source: bool,
    pub cache_format: Option<TwilightPluginIndexCacheFormat>,
    pub trust_store_error: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightPluginInstallEvidence {
    pub source_label: String,
    pub index_source_url: Option<String>,
    pub configured_index_url: Option<String>,
    pub loaded_from: String,
    pub fetched_at: Option<String>,
    pub expires_at: Option<String>,
    pub stale: bool,
    pub expired: bool,
    pub origin_verified: bool,
    pub cache_format: Option<TwilightPluginIndexCacheFormat>,
    pub expected_package_sha256: Option<String>,
    pub package_sha256: Option<String>,
    pub checksum_verified: bool,
    pub manifest_verified: bool,
    pub verification: Option<TwilightPluginVerification>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TwilightMediaProviderCapability {
    Search,
    PlaybackUrl,
    Mv,
    Lyrics,
    Cover,
    Playlist,
    Library,
    Login,
    Download,
}

/// Complete list of all 70 provider methods from `packages/plugin-api` and `src/main/plugins/host.ts`.
pub const TWILIGHT_MEDIA_PROVIDER_METHODS: [&str; 70] = [
    "getPlaybackUrl",
    "getTrackMv",
    "getLyrics",
    "searchSongs",
    "searchAlbums",
    "searchPlaylists",
    "searchArtists",
    "fetchPlaylistTracks",
    "fetchPlaylistTracksPage",
    "readPlaylistImportPage",
    "createDownload",
    "getDownloadStatus",
    "getDownloadFile",
    "cancelDownload",
    "checkLogin",
    "getProfile",
    "logout",
    "openOfficialLogin",
    "sendCaptcha",
    "loginByPhonePassword",
    "loginByPhoneCaptcha",
    "loginByEmailPassword",
    "loginWithServer",
    "getQrLogin",
    "getQrKey",
    "getQrImage",
    "checkQrLogin",
    "fetchUserLibrary",
    "fetchLikedTracks",
    "fetchLikedTracksPage",
    "fetchCloudSongsPage",
    "prepareCloudUpload",
    "completeCloudUpload",
    "getCloudDownloadUrl",
    "fetchRecommendSongs",
    "fetchRecommendPlaylists",
    "fetchPlaylistCategories",
    "fetchDiscoveryPlaylists",
    "fetchHighQualityPlaylists",
    "fetchToplists",
    "fetchPersonalFm",
    "fetchPrivateContent",
    "fetchArtistTopSongs",
    "fetchArtistAlbums",
    "fetchSavedAlbums",
    "fetchSavedArtists",
    "fetchArtistIntro",
    "fetchArtistMetadata",
    "fetchAlbumMetadata",
    "fetchArtistFollowState",
    "fetchAlbumTracks",
    "fetchAlbumIdentity",
    "searchRecordingIdentities",
    "fetchArtistIdentity",
    "fetchArtistPlaylists",
    "fetchUserPlaylistsByUid",
    "fetchUserFollows",
    "fetchUserFolloweds",
    "fetchPlayRecords",
    "fetchRecentSongs",
    "reportListening",
    "fetchIntelligenceList",
    "followArtist",
    "followUser",
    "likeTrack",
    "isTrackLiked",
    "createPlaylist",
    "deletePlaylist",
    "addTracksToPlaylist",
    "removeTracksFromPlaylist",
];

pub fn is_valid_provider_method(method: &str) -> bool {
    TWILIGHT_MEDIA_PROVIDER_METHODS.contains(&method)
}

pub fn is_idempotent_write_method(method: &str) -> bool {
    matches!(
        method,
        "reportListening"
            | "likeTrack"
            | "followArtist"
            | "followUser"
            | "createPlaylist"
            | "deletePlaylist"
            | "addTracksToPlaylist"
            | "removeTracksFromPlaylist"
            | "completeCloudUpload"
            | "createDownload"
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QrStatusCodes {
    pub waiting: i64,
    pub scanned: Option<i64>,
    pub expired: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denied: Option<i64>,
    pub success: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginExtraAction {
    pub label: String,
    pub icon: String,
    pub method: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderHomePresentation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_login: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDiscoveryPresentation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_sort: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStreamingSection {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_login: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eyebrow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightProviderUiMetadata {
    #[serde(default)]
    pub icon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default = "default_auth_type")]
    pub auth_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qr_status_codes: Option<QrStatusCodes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_browser_button: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_extra_actions: Option<Vec<LoginExtraAction>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streaming_home: Option<ProviderHomePresentation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streaming_discovery: Option<ProviderDiscoveryPresentation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streaming_sections: Option<Vec<ProviderStreamingSection>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streaming_library_tab: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streaming_search: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unified_library: Option<bool>,
}

fn default_auth_type() -> String {
    "qr".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightMediaProviderRegistration {
    pub id: String,
    pub name: String,
    pub plugin_id: String,
    #[serde(default)]
    pub capabilities: Vec<TwilightMediaProviderCapability>,
    #[serde(default)]
    pub supported_methods: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<TwilightProviderUiMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TwilightUiContributionKind {
    SidebarPage,
    PlayerBarButton,
    SettingsPanel,
    LocalSidebarItem,
    StreamingHome,
    TitleBarButton,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightUiContribution {
    pub id: String,
    pub plugin_id: String,
    pub kind: TwilightUiContributionKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_load: Option<bool>,
}

/// Declarative Host Dynamic Island overlay configuration normalized by `configure`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayNotification {
    pub kind: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}
