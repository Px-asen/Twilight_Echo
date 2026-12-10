//! Error types for the Twilight Echo theme and archive engine.

use thiserror::Error;

/// Unified error type returned by theme validation, Workshop compilation, and archive operations.
#[derive(Debug, Error)]
pub enum ThemeError {
    /// Theme token ID or value failed validation.
    #[error("invalid theme token `{id}`: {reason}")]
    InvalidToken {
        /// Token identifier (for example `color.primary.500`).
        id: String,
        /// Validation failure reason.
        reason: String,
    },

    /// Theme shell layout failed 4x4 grid or rectangular slot validation.
    #[error("invalid theme shell layout: {0:?}")]
    InvalidLayout(Vec<String>),

    /// Theme mode object contains unsupported domains, keys, or option values.
    #[error("unsupported theme modes: {0:?}")]
    UnsupportedModes(Vec<String>),

    /// Workshop editor or project schema/diagnostic validation failed.
    #[error("invalid workshop project: {0}")]
    InvalidWorkshopProject(String),

    /// CSS parsing or static security validation failed.
    #[error("invalid theme stylesheet: {0}")]
    InvalidCss(String),

    /// ZIP archive structure or security boundary check failed.
    #[error("archive security check failed: {0}")]
    ArchiveSecurity(String),

    /// Theme asset content, type, or declaration mismatch.
    #[error("invalid theme asset: {0}")]
    InvalidAsset(String),

    /// Plugin manifest or theme contribution validation failed.
    #[error("invalid plugin theme contribution: {0}")]
    InvalidPluginContribution(String),

    /// Underlying JSON serialization/deserialization error.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Underlying ZIP archive I/O or container error.
    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    /// Underlying filesystem I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Convenience result alias for `twilight-theme`.
pub type ThemeResult<T> = Result<T, ThemeError>;
