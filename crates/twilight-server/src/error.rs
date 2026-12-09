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

    /// Optimistic concurrency / CAS token or revision conflict (`409`).
    #[error("conflict: {0}")]
    Conflict(String),

    /// Caller lacks permission (`remotePluginManagement` disabled, built-in uninstall, elevation required) (`403`).
    #[error("forbidden: {0}")]
    Forbidden(String),

    /// Authentication/token verification failed over Named Pipe IPC (`401`).
    #[error("unauthorized: {0}")]
    Unauthorized(String),

    /// Requested server profile, run descriptor, snapshot, or resource not found (`404`).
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

    /// Wrapped `twilight-db` error.
    #[error("database error: {0}")]
    Db(#[from] twilight_db::DbError),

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

impl ServerError {
    /// Canonical Electron/HTTP-compatible error code string serialized across Admin Named Pipe & RPC envelopes.
    #[must_use]
    pub fn error_code(&self) -> Option<&'static str> {
        match self {
            Self::InvalidArgument(_) => Some("INVALID_ARGUMENT"),
            Self::Locked(_) => Some("LOCKED"),
            Self::Conflict(_) => Some("CONFLICT"),
            Self::Forbidden(_) => Some("FORBIDDEN"),
            Self::Unauthorized(_) => Some("UNAUTHORIZED"),
            Self::NotFound(_) => Some("NOT_FOUND"),
            Self::Core(twilight_core::CoreError::Conflict(_)) => Some("CONFLICT"),
            Self::Core(twilight_core::CoreError::NotFound(_)) => Some("NOT_FOUND"),
            Self::Core(twilight_core::CoreError::InvalidArgument(_)) => Some("INVALID_ARGUMENT"),
            Self::Plugins(twilight_plugins::PluginError::NotFound(_)) => Some("NOT_FOUND"),
            Self::Plugins(twilight_plugins::PluginError::InvalidInput(_)) => {
                Some("INVALID_ARGUMENT")
            }
            Self::Plugins(twilight_plugins::PluginError::Security(_)) => Some("FORBIDDEN"),
            _ => None,
        }
    }

    /// Maps a `ServerError` into a `twilight_bridge::BridgeError` preserving HTTP status semantics
    /// (`400`, `401`, `403`, `404`, `409`).
    #[must_use]
    pub fn into_bridge_error(self) -> twilight_bridge::BridgeError {
        match self {
            Self::InvalidArgument(m) => twilight_bridge::BridgeError::InvalidArgument(m),
            Self::Unauthorized(m) => twilight_bridge::BridgeError::Unauthorized(m),
            Self::Forbidden(m) => {
                twilight_bridge::BridgeError::Unauthorized(format!("forbidden: {m}"))
            }
            Self::NotFound(m) => twilight_bridge::BridgeError::NotFound(m),
            Self::Conflict(m) | Self::Locked(m) => twilight_bridge::BridgeError::Conflict(m),
            Self::Bridge(b) => b,
            Self::Core(twilight_core::CoreError::InvalidArgument(m)) => {
                twilight_bridge::BridgeError::InvalidArgument(m)
            }
            Self::Core(twilight_core::CoreError::NotFound(m)) => {
                twilight_bridge::BridgeError::NotFound(m)
            }
            Self::Core(twilight_core::CoreError::Conflict(m)) => {
                twilight_bridge::BridgeError::Conflict(m)
            }
            Self::Core(twilight_core::CoreError::Bridge(b)) => b,
            other => twilight_bridge::BridgeError::Protocol(other.to_string()),
        }
    }

    /// Reconstructs a typed `ServerError` from a wire error code + message.
    #[must_use]
    pub fn from_wire(code: Option<&str>, message: String) -> Self {
        match code.map(str::to_ascii_uppercase).as_deref() {
            Some("INVALID_ARGUMENT") => Self::InvalidArgument(message),
            Some("LOCKED") => Self::Locked(message),
            Some("CONFLICT") => Self::Conflict(message),
            Some("FORBIDDEN") | Some("UNSUPPORTED_CAPABILITY") => Self::Forbidden(message),
            Some("UNAUTHORIZED") => Self::Unauthorized(message),
            Some("NOT_FOUND") => Self::NotFound(message),
            _ => Self::Runtime(message),
        }
    }
}

pub type ServerResult<T> = Result<T, ServerError>;
