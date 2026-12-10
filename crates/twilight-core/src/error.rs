//! Structured error and result types for `twilight-core`.

use std::fmt;

/// Unified result alias across `twilight-core` services.
pub type CoreResult<T> = Result<T, CoreError>;

/// Top-level error enum wrapping persistence, media, audio engine, and watcher errors.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    /// SQLite / `twilight-db` failure.
    #[error("database error: {0}")]
    Db(#[from] twilight_db::DbError),

    /// Media / tag / CUE / lyrics failure.
    #[error("media error: {0}")]
    Media(#[from] twilight_media::MediaError),

    /// Native audio engine (`tae`) failure.
    #[error("audio engine error: {0}")]
    Audio(#[from] tae::TaeError),

    /// Remote network sources, radio, or podcast failure.
    #[error("network source error: {0}")]
    Network(#[from] twilight_network::NetworkError),

    /// Sandboxed plugin runtime or NCM gateway failure.
    #[error("plugin error: {0}")]
    Plugin(#[from] twilight_plugins::PluginError),

    /// Audio Bridge, SyncGroup, cast, or LAN remote failure.
    #[error("bridge error: {0}")]
    Bridge(#[from] twilight_bridge::BridgeError),

    /// Theme / appearance engine failure.
    #[error("theme error: {0}")]
    Theme(#[from] twilight_theme::ThemeError),

    /// Filesystem watcher (`notify`) failure.
    #[error("watcher error: {0}")]
    Watch(#[from] notify::Error),

    /// Filesystem I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization/deserialization failure.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Invalid argument or out-of-range configuration value.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    /// Requested track, queue, page, or preset does not exist.
    #[error("not found: {0}")]
    NotFound(String),

    /// State/revision conflict or concurrency guard failure.
    #[error("state conflict: {0}")]
    Conflict(String),
}

impl CoreError {
    /// Creates an [`CoreError::InvalidArgument`] from any displayable value.
    pub fn invalid_arg(msg: impl fmt::Display) -> Self {
        Self::InvalidArgument(msg.to_string())
    }
}
