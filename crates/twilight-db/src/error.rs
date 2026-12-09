//! Error and result types for `twilight-db`.

use std::fmt;

/// Result type returned by all `twilight-db` operations.
pub type DbResult<T> = Result<T, DbError>;

/// Structured error variants produced by the database engine, search index,
/// selection lease manager, queue maintainer, and legacy incremental syncer.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// Underlying SQLite / `rusqlite` failure.
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// Filesystem I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization or deserialization failure.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Optimistic concurrency / CAS revision check failed.
    #[error("stale revision: expected {expected}, actual {actual}")]
    StaleRevision {
        /// Revision supplied by the caller.
        expected: i64,
        /// Current revision stored in the database.
        actual: i64,
    },

    /// The frozen library classification can no longer authorize this action.
    #[error("分类或音乐库已变化，请刷新后重试")]
    GenreBrowseChanged,

    #[error("人物作品或音乐库已变化，请刷新后重试")]
    ExplorationChanged,
    /// The displayed album can no longer authorize this particular release.
    #[error("专辑收录的具体发行已变化，请重新读取专辑")]
    AlbumReleaseChanged,

    /// Requested record, lease, or queue entry was not found or expired.
    #[error("not found: {0}")]
    NotFound(String),

    /// Capacity limit exceeded (e.g. selection sessions/ranges, queue edit batch).
    #[error("capacity exceeded: {0}")]
    Capacity(String),

    /// Invalid input parameter or schema constraint violation.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    /// Background writer thread stopped or disconnected.
    #[error("database writer channel closed")]
    ChannelClosed,

    /// Legacy database read-only inspection or incremental sync error.
    #[error("legacy sync error: {0}")]
    Sync(String),
}

impl DbError {
    /// Builds an [`DbError::InvalidArgument`] error from any displayable value.
    pub fn invalid_arg(msg: impl fmt::Display) -> Self {
        Self::InvalidArgument(msg.to_string())
    }
}
