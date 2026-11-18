//! Unified error and result types for `twilight-server`.

use thiserror::Error;

/// Error returned across headless server profile, admin pipe, backup, migration, upgrade, and SCM service layers.
#[derive(Debug, Error)]
pub enum ServerError {
    /// Invalid CLI flag, non-absolute path, or invalid profile/manifest schema.
    #[error("{0}")]
    InvalidArgument(String),

    /// Profile lock held by a running process or concurrent upgrade lock.
    #[error("{0}")]
    Locked(String),

    /// Authentication/token verification failed over Named Pipe IPC.
    #[error("unauthorized: {0}")]
    Unauthorized(String),

    /// Requested server profile, run descriptor, snapshot, or resource not found.
    #[error("not found: {0}")]
    NotFound(String),

    /// Server runtime, IPC timeout, or SCM service error.
    #[error("{0}")]
    Runtime(String),

    /// Wrapped `std::io::Error`.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// Wrapped `serde_json::Error`.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    /// Wrapped SQLite verification error (`PRAGMA quick_check`).
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// Wrapped `twilight-bridge` error.
    #[error("bridge error: {0}")]
    Bridge(#[from] twilight_bridge::BridgeError),

    /// Wrapped `twilight-plugins` error.
    #[error("plugin error: {0}")]
    Plugins(#[from] twilight_plugins::PluginError),

    /// Wrapped `twilight-core` error.
    #[error("core error: {0}")]
    Core(#[from] twilight_core::CoreError),

    /// Wrapped `tae` native engine error.
    #[error("audio engine error: {0}")]
    Engine(#[from] tae::TaeError),
}

pub type ServerResult<T> = Result<T, ServerError>;
