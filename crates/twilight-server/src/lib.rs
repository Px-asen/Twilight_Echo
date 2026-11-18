//! Twilight Echo Standalone Headless Server, Admin Named-Pipe CLI & Windows SCM Service Host.

pub mod admin;
pub mod cli;
pub mod credentials;
pub mod error;
pub mod maintenance;
pub mod migration;
pub mod profile;
pub mod runtime;
pub mod service;
pub mod upgrade;

pub use admin::{AdminAddress, AdminRequest, ServerAdminHandle, request_server_admin};
pub use cli::{CommonArgs, ServerCli, ServerCommand, run_cli};
pub use credentials::{
    ServerCredentialEnvelope, derive_credential_entropy, protect_server_secret,
    unprotect_server_secret,
};
pub use error::{ServerError, ServerResult};
pub use maintenance::{
    InventoryEntry, SnapshotManifest, backup_server_profile, new_destination,
    restore_server_profile, snapshot_locked_server_profile, verify_sqlite_databases,
};
pub use migration::{
    DesktopMigrationBundle, MigrateOptions, MigrationReport, export_desktop_migration, run_migrate,
};
pub use profile::{
    SERVER_LOCK_FILE, SERVER_PROFILE_FILE, SERVER_RUN_FILE, SERVER_SERVICE_LOG_FILE, ServerProfile,
    ServerProfileLock, initialize_server_profile, is_process_alive, lock_server_profile,
    read_server_profile, require_absolute_path, unlock_stopped_server_profile,
};
pub use runtime::{CoreRequestEnvelope, ServerHealthStatus, ServerRuntime, ServerRuntimeOptions};
pub use service::{
    DEFAULT_SERVICE_NAME, append_service_log, run_console_host, run_windows_scm_service,
};
pub use upgrade::{
    ServerInstanceRef, UpgradeOptions, UpgradePhase, UpgradeReceipt, read_upgrade_receipt,
    recover_upgrade, rollback_server, unlock_upgrade, upgrade_server,
};
