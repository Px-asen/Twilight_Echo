//! Error types and error-code classifications for remote network sources,
//! streaming caches, metadata enrichment, radio stations, and podcast feeds.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Canonical error classification matching legacy Electron `NetworkSourceErrorCode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NetworkSourceErrorCode {
    Auth,
    Timeout,
    Network,
    NotFound,
    Denied,
    InvalidProfile,
    UnsupportedProtocol,
}

impl NetworkSourceErrorCode {
    /// Returns the camelCase wire identifier for this error code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::Timeout => "timeout",
            Self::Network => "network",
            Self::NotFound => "notFound",
            Self::Denied => "denied",
            Self::InvalidProfile => "invalidProfile",
            Self::UnsupportedProtocol => "unsupportedProtocol",
        }
    }
}

/// Errors returned across `twilight-network`.
#[derive(Debug, Error)]
pub enum NetworkError {
    /// Protocol-level or source-level failure mapped to a canonical `NetworkSourceErrorCode`.
    #[error("{code:?}: {message}")]
    Source {
        code: NetworkSourceErrorCode,
        message: String,
    },

    /// Remote server refused, ignored, or returned an invalid HTTP `206 Content-Range` resume.
    #[error("remote server does not support range resume from offset {requested_offset}: {detail}")]
    ResumeUnsupported {
        requested_offset: u64,
        detail: String,
    },

    /// Validation failure on URLs, paths, limits, or user input.
    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// Maximum size or entry count limit exceeded.
    #[error("limit exceeded: {0}")]
    LimitExceeded(String),

    /// Credential encryption or decryption failure.
    #[error("credential vault error: {0}")]
    Crypto(String),

    /// Upstream HTTP status failure outside expected ranges.
    #[error("HTTP {status}: {message}")]
    HttpStatus { status: u16, message: String },

    /// XML/RSS/Atom/PROPFIND/DIDL parse failure.
    #[error("parse error: {0}")]
    Parse(String),

    /// Local filesystem I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization or deserialization failure.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    /// Shared media crate error (atomic JSON envelope, tag parser).
    #[error("media error: {0}")]
    Media(#[from] twilight_media::MediaError),
}

impl NetworkError {
    /// Constructs a `Source` error with the given classification and message.
    pub fn source(code: NetworkSourceErrorCode, message: impl Into<String>) -> Self {
        Self::Source {
            code,
            message: message.into(),
        }
    }

    /// Returns the `NetworkSourceErrorCode` associated with this error, if applicable.
    #[must_use]
    pub const fn source_code(&self) -> NetworkSourceErrorCode {
        match self {
            Self::Source { code, .. } => *code,
            Self::ResumeUnsupported { .. } | Self::HttpStatus { .. } | Self::Parse(_) => {
                NetworkSourceErrorCode::Network
            }
            Self::InvalidInput(_) | Self::LimitExceeded(_) | Self::Json(_) => {
                NetworkSourceErrorCode::InvalidProfile
            }
            Self::Crypto(_) => NetworkSourceErrorCode::Auth,
            Self::Io(_) | Self::Media(_) => NetworkSourceErrorCode::Network,
        }
    }

    /// Maps an HTTP status code into a canonical `NetworkSourceErrorCode`.
    #[must_use]
    pub const fn code_from_http_status(status: u16) -> NetworkSourceErrorCode {
        match status {
            401 => NetworkSourceErrorCode::Auth,
            403 => NetworkSourceErrorCode::Denied,
            404 | 410 => NetworkSourceErrorCode::NotFound,
            408 | 504 => NetworkSourceErrorCode::Timeout,
            _ => NetworkSourceErrorCode::Network,
        }
    }
}

/// Convenience result alias for `twilight-network`.
pub type NetworkResult<T> = Result<T, NetworkError>;
