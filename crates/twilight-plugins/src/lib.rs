//! Sandboxed Zero-WebView2 plugin runtime (`rquickjs`), Pure-Rust NCM API Gateway,
//! `.tep` package & Ed25519 marketplace verifier, DPAPI secrets, and declarative GPUI experiences.

pub mod audio_diagnostic_report;
pub mod error;
pub mod experience;
pub mod manifest;
pub mod metadata_realm;
pub mod playlist_file;
pub mod playlist_http;
pub mod mv_media;
pub mod movie_lookup;
pub mod ncm;
pub mod package;
pub mod powerpulse;
pub mod proxy;
pub mod runtime;
pub mod trust;
pub mod types;
pub mod version;

use serde::{Deserialize, Serialize};

/// Legacy M0 plugin summary descriptor preserved for workspace compatibility.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginDescriptor {
    pub id: String,
    pub name: String,
    pub version: String,
    pub enabled: bool,
}

pub use error::{PluginError, Result, redact_sensitive_text};
pub use experience::{
    ExperienceActionEvent, ExperienceLaunch, ExperienceRateLimiter, ExperienceSidebarOptions,
    ExperienceUiSchema, ExperienceWidget, PluginExperience, PluginSettingField,
    PluginSettingFieldType, PluginSettingSelectOption, extract_settings_schema,
    normalize_experiences, normalize_plugin_settings_values,
};
pub use manifest::{
    canonicalize_plugin_manifest_paths, normalize_manifest_relative_path, validate_plugin_manifest,
};
pub use ncm::cache::{NcmSongCache, canonicalize_cdn_asset_key};
pub use ncm::cloud::{CoreNcmCloudTransferService, parse_cloud_filename};
pub use ncm::gateway::{NcmGatewayConfig, NcmGatewayResponse, PureRustNcmGateway};
pub use ncm::listening::{
    CoreNcmListeningSync, NcmListeningReportInput, NcmListeningReportOutcome,
};
pub use ncm::ncbl::{build_scrobble_ncbl_pair, decode_ncbl_v3_with_key_a, encode_ncbl_v3};
pub use package::{
    PluginSettingsRepository, PluginStatePersistence, SecureStorageBackend, SecureValueEnvelope,
    StagedPluginSwap, extract_tep_package, trial_staged_plugin_candidate,
};
pub use proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode};
pub use runtime::coordinator::{PluginCircuitSnapshot, PluginHostIdleTracker, PluginRpcCoordinator};
pub use runtime::host_api::async_trait_shim::{HostServices, NoopHostServices};
pub use runtime::manager::{
    PluginIsolationMode, PluginManager, PluginManagerConfig, PluginRuntimeEvent,
    PluginWorkerDiagnostics, PluginWorkerHealthState, ProviderCallOptions, RpcPriority,
    SandboxedPluginInstance,
};
pub use runtime::worker_host::locate_plugin_host_exe;
pub use runtime::qishui::QishuiAuthBridge;
pub use runtime::polyfills::{
    PLUGIN_LOG_DEFAULT_TAIL_BYTES, PLUGIN_LOG_MAX_BYTES, append_rotating_plugin_log,
    clear_plugin_log, read_plugin_log_tail,
};
pub use trust::{
    OFFICIAL_PLUGIN_INDEX_URL, PluginIndexService, TrustedPluginPublisherRegistry,
    build_signed_entry_payload, canonical_json_stringify, compute_index_entry_fingerprint,
    hex_sha256, origin_of_url,
};
pub use types::{
    INTERNAL_NCM_PLUGIN_ID, OverlayNotification, OverlayRuntimeState, QISHUI_PLUGIN_ID,
    QQMUSIC_PLUGIN_ID, TWILIGHT_MEDIA_PROVIDER_METHODS, TWILIGHT_PLUGIN_API_VERSION,
    TwilightMediaProviderRegistration, TwilightPluginDescriptor, TwilightPluginIndexEntry,
    TwilightPluginIndexStatus, TwilightPluginInstallEvidence, TwilightPluginInstallPreview,
    TwilightPluginManifest, TwilightPluginPermission, TwilightPluginSignatureStatus,
    TwilightPluginStateRecord, TwilightPluginStatus, TwilightPluginType,
    TwilightPluginVerification, TwilightPluginVerificationLevel, TwilightUiContribution,
    TwilightUiContributionKind, inspect_manifest_compatibility, inspect_official_plugin_compatibility,
    is_adapted_plugin_version,
    normalize_overlay_config,
};
pub use version::{
    PluginDependencyRecord, PluginStartupPlan, compare_semver, is_compatible_version_range,
    is_supported_semver_range, is_valid_semver, plan_plugin_startup,
};
