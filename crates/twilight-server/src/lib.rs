//! Twilight Echo Standalone Headless Server, Admin Named-Pipe CLI & Windows SCM Service Host.

pub mod admin;
pub mod cli;
pub mod credentials;
pub mod dsp;
pub mod error;
pub mod maintenance;
pub mod migration;
pub mod plugins;
pub mod profile;
pub mod runtime;
pub mod service;
pub mod upgrade;

pub use admin::{
    ADMIN_MAX_LINE_BYTES, AdminAddress, AdminRequest, ServerAdminHandle, request_server_admin,
    request_server_admin_sync,
};
pub use cli::{CommonArgs, ServerCli, ServerCommand, run_cli};
pub use credentials::{
    ServerCredentialEnvelope, derive_credential_entropy, protect_server_secret,
    unprotect_server_secret,
};
pub use dsp::{
    DSP_UPLOAD_CHUNK_BYTES, DSP_UPLOAD_MAX_BYTES, DspAssetCatalog, DspAssetRecord,
    DspServerManager, ParsedTedspArchive, PersistedVst3Plugin, TedspArchiveAssetEntry,
    TedspArchiveManifest, TedspAssetMeta, TedspProfile, build_default_dsp_graph,
    build_tedsp_archive_bytes, collect_dsp_asset_ids, infer_dsp_upload_kind,
    is_safe_archive_entry_path, parse_tedsp_archive_bytes, read_stored_zip, valid_dsp_upload_file,
    write_stored_zip,
};
pub use error::{ServerError, ServerResult};
pub use maintenance::{
    InventoryEntry, SnapshotManifest, backup_server_profile, new_destination,
    restore_server_profile, snapshot_locked_server_profile, verify_sqlite_databases,
};
pub use migration::{
    BundleConfigFiles, DesktopMigrationBundle, MigrateOptions, MigrateRestoreOptions,
    MigrationCounts, MigrationReport, PathMapping, export_desktop_migration, run_migrate,
};
pub use plugins::{
    PLUGIN_HOST_COMPAT_VERSION, PLUGIN_TRANSFER_CHUNK_BYTES, PLUGIN_UPLOAD_MAX_BYTES,
    ServerPluginManager,
};
pub use profile::{
    SERVER_LOCK_FILE, SERVER_PROFILE_FILE, SERVER_RUN_FILE, SERVER_SERVICE_LOG_FILE, ServerProfile,
    ServerProfileLock, initialize_server_profile, is_process_alive, lock_server_profile,
    read_server_profile, require_absolute_path, unlock_stopped_server_profile,
};
pub use runtime::{
    CoreRequestEnvelope, ServerHealthStatus, ServerRuntime, ServerRuntimeOptions,
    resolve_server_remote_static_root,
};
pub use service::{
    DEFAULT_SERVICE_NAME, DEFAULT_START_TIMEOUT_MS, DEFAULT_STOP_TIMEOUT_MS, ServiceManageAction,
    ServiceTimeouts, WindowsServiceInfo, append_service_log, build_service_binary_path,
    build_service_plan, query_windows_service_scm, quote_windows_arg,
    reconfigure_windows_service_scm, run_console_host, run_service_manage, run_windows_scm_service,
    validate_service_name,
};
pub use upgrade::{
    PendingTransition, ServerInstanceRef, UpgradeOptions, UpgradePhase, UpgradeReceipt,
    UpgradeServiceRef, ValidatedServerPackage, probe_server_instance, read_upgrade_receipt,
    rebase_upgraded_settings, recover_upgrade, resolve_candidate_executable, rollback_server,
    unlock_upgrade, upgrade_server, validate_server_package,
};
