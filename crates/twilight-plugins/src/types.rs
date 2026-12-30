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
    Decoder,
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
    #[serde(rename = "device:battery:read")]
    BatteryRead,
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
            Self::BatteryRead => "device:battery:read",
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
            "device:battery:read" => Some(Self::BatteryRead),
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

/// A local audio format decoder registered by a sandboxed plugin.
///
/// The host only keeps routing metadata here. The plugin owns format probing,
/// decryption and the seekable byte stream implementation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightDecoderRegistration {
    pub id: String,
    pub name: String,
    pub plugin_id: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub magic: Vec<String>,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub supported_methods: Vec<String>,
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
    SidebarWidget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submit_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experience_id: Option<String>,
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

/// Live host-owned Dynamic Island overlay state driven by `twilight.overlay.{show,hide,configure}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OverlayRuntimeState {
    pub owner_plugin_id: Option<String>,
    pub visible: bool,
    pub config: Value,
}

/// Normalizes a partial `TwilightOverlayConfigInput` into a clamped, complete `TwilightOverlayConfig`.
pub fn normalize_overlay_config(input: &Value) -> Value {
    fn bounded(v:&Value, field:&str, default:i64, min:i64,max:i64)->i64 {
        v.get(field).and_then(Value::as_f64).filter(|f|f.is_finite())
            .map(|n|(n+0.5).floor().clamp(min as f64,max as f64) as i64).unwrap_or(default)
    }
    fn color(v:&Value,k:&str,default:&str)->String{
        v[k].as_str().map(str::trim).filter(|v| v.len()==7 && v.starts_with('#') && v.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit))
            .unwrap_or(default).to_ascii_lowercase()
    }
    fn choice<'a>(v:&'a Value,k:&str,allowed:&[&str],default:&'a str)->&'a str{
        v[k].as_str().filter(|s|allowed.contains(s)).unwrap_or(default)
    }
    let (a,l,c,b)=(&input["appearance"],&input["layout"],&input["components"],&input["behavior"]);
    let mut parts=serde_json::json!({"collapsedContent":choice(c,"collapsedContent",&["track","lyric"],"artwork")});
    for key in ["cover","visualizer","lyric","progress","time","favorite","skip","volume"] {
        parts[key]=Value::Bool(c[key].as_bool().unwrap_or(true));
    }
    serde_json::json!({
        "appearance":{
            "backgroundColor":color(a,"backgroundColor","#000000"), "backgroundOpacity":bounded(a,"backgroundOpacity",100,30,100),
            "textColor":color(a,"textColor","#ffffff"), "accentColor":color(a,"accentColor","#ff8fb6"),
            "accentSource":choice(a,"accentSource",&["cover"],"custom"), "visualizerColor":color(a,"visualizerColor","#a89de3"),
            "fontScale":bounded(a,"fontScale",100,80,130),"collapsedRadius":bounded(a,"collapsedRadius",25,0,32),
            "expandedRadius":bounded(a,"expandedRadius",58,16,72),"audioReactive":a["audioReactive"].as_bool().unwrap_or(true)
        },
        "layout":{"collapsedWidth":bounded(l,"collapsedWidth",212,160,360),"collapsedHeight":bounded(l,"collapsedHeight",48,36,64),
           "expandedWidth":bounded(l,"expandedWidth",430,360,560),"anchor":choice(l,"anchor",&["left","right"],"center"),
           "offsetX":bounded(l,"offsetX",0,-600,600),"offsetY":bounded(l,"offsetY",12,0,200),"display":choice(l,"display",&["primary"],"main-window")},
        "components":parts,
        "behavior":{"expandTrigger":choice(b,"expandTrigger",&["click"],"hover"),"collapseDelayMs":bounded(b,"collapseDelayMs",420,0,3000),
            "motion":choice(b,"motion",&["off","fast","slow"],"normal"),"visibility":choice(b,"visibility",&["when-track","when-playing"],"always")}
    })
}

/// Trust, checksum, signature, and permission evidence displayed in `PluginInstallConfirmModal`
/// before committing a `.tep`, unpacked dev directory, or marketplace plugin install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwilightPluginInstallPreview {
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub source_kind: String,
    pub source_location: String,
    pub sha256: Option<String>,
    pub signature_status: String,
    pub publisher: Option<String>,
    pub key_fingerprint_sha256: Option<String>,
    pub official: bool,
    pub permissions: Vec<String>,
    pub risk_warnings: Vec<String>,
    pub already_installed_version: Option<String>,
    pub built_in_blocked: bool,
    pub compatibility_note: Option<String>,
    pub staged_path: Option<PathBuf>,
}

fn official_pins(plugin_id: &str) -> Option<&'static [(&'static str, &'static str)]> {
    use crate::runtime::{official_bili, official_kugou, official_qq, official_youtube};
    match plugin_id {
        official_bili::ID => Some(official_bili::PINS),
        official_kugou::ID => Some(official_kugou::PINS),
        official_youtube::ID => Some(official_youtube::PINS),
        QQMUSIC_PLUGIN_ID => Some(official_qq::PINS),
        _ => None,
    }
}

/// False when this player lacks the native support a known provider release needs to run.
/// Plugins without a native adapter are always accepted here.
pub fn is_adapted_plugin_version(plugin_id: &str, version: &str) -> bool {
    official_pins(plugin_id).is_none_or(|pins| pins.iter().any(|(v, _)| *v == version))
}

/// Show the same reviewed versions in the install preview and the installed plugin list.
/// Entry bytes are verified separately at activation; this is not a permission grant.
pub fn inspect_manifest_compatibility(
    manifest: &TwilightPluginManifest,
) -> Option<(&'static str, &'static str)> {
    if official_pins(&manifest.id).is_none() {
        return inspect_official_plugin_compatibility(&manifest.id);
    }
    if !is_adapted_plugin_version(&manifest.id, &manifest.version) {
        return Some(("版本未适配", "当前播放器尚未适配此版本，请使用已适配的官方插件包。"));
    }
    if manifest.main.as_deref() != Some("index.mjs")
        || !manifest.permissions.contains(&TwilightPluginPermission::Network)
    {
        return Some(("插件包不匹配", "入口或网络权限与官方插件不符，请重新安装官方插件包。"));
    }
    inspect_official_plugin_compatibility(&manifest.id)
}

/// ID-level description for callers without an installed manifest.
pub fn inspect_official_plugin_compatibility(plugin_id: &str) -> Option<(&'static str, &'static str)> {
    match plugin_id {
        "com.twilightecho.tool.wallpaper-engine" => Some((
            "原生动态背景",
            "2.1.0 支持视频、网页与 WebWallGL 场景，属性热更新、交互、构图和重启恢复。应用类项目显示预览图片。",
        )),
        "com.twilightecho.provider.kugou" => Some((
            "原生全功能",
            "已在隔离运行时原生支持免责确认、公开搜索、扫码登录、推荐/私人歌单、KRC 歌词与流媒体授权（可选连接本机回环 externalBaseUrl 服务）；私人曲库与播放需登录酷狗账号。",
        )),
        crate::runtime::official_bili::ID => Some(("原生流媒体", "搜索和播放需要登录 Bilibili。")),
        QQMUSIC_PLUGIN_ID => Some(("原生流媒体", "首次使用需确认免责声明，播放需要登录 QQ 音乐。")),
        "com.twilightecho.provider.ytmusic" => Some((
            "原生流媒体",
            "原生支持搜索、OAuth 与 Cookie 账号边界、直链播放及隔离 QuickJS 播放器脚本签名与 n 参数解析。",
        )),
        "com.twilightecho.experience.rhine-lab" => Some((
            "原生 GPUI 档案馆",
            "通过原生档案馆打开，不使用插件的 HTML 体验窗口。",
        )),
        "com.github.iris-sci.playlist-bridge" => Some((
            "原包支持",
            "固定版 2.0.0 与本地 2.0.1 原包支持原生设置、目录扫描、多编码歌单解析与批量导入；两个版本均已验证独立插件进程、两处设置入口和重启恢复。",
        )),
        _ => None,
    }
}
