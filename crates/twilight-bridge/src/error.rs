//! Error and result types shared across `twilight-bridge`.

use thiserror::Error;

/// Unified error type returned by Bridge, Sync Group, Cast, and LAN Remote operations.
#[derive(Debug, Error)]
pub enum BridgeError {
    /// Invalid configuration, URI, format descriptor, or argument.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    /// Authentication, token pinning, certificate pinning, or pairing failure.
    #[error("unauthorized: {0}")]
    Unauthorized(String),

    /// Caller rate limit or concurrency cap exceeded.
    #[error("rate limited: {0}")]
    RateLimited(&'static str),

    /// Requested resource, session, or pair ticket was not found or expired.
    #[error("not found: {0}")]
    NotFound(String),

    /// Optimistic concurrency conflict (e.g. stale queue revision or state mismatch).
    #[error("conflict: {0}")]
    Conflict(String),

    /// TLS / X.509 identity or handshake error.
    #[error("tls error: {0}")]
    Tls(String),

    /// Wire framing, protobuf, SSDP, UPnP XML, SOAP, or HTTP protocol violation.
    #[error("protocol error: {0}")]
    Protocol(String),

    /// Operation exceeded its liveness, prepare, or network deadline.
    #[error("timeout: {0}")]
    Timeout(String),

    /// Multi-room sync skew, boundary divergence, or state machine fault.
    #[error("sync fault: {0}")]
    SyncFault(String),

    /// Wrapped `std::io::Error`.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// Wrapped `serde_json::Error`.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    /// Wrapped native audio engine (`tae`) error.
    #[error("native audio engine error: {0}")]
    Engine(#[from] tae::TaeError),

    /// Wrapped `reqwest` HTTP client error (boxed to keep `BridgeError` compact).
    #[error("http client error: {0}")]
    HttpClient(#[from] Box<reqwest::Error>),
}

impl From<reqwest::Error> for BridgeError {
    fn from(value: reqwest::Error) -> Self {
        Self::HttpClient(Box::new(value))
    }
}

/// Convenience result alias for `twilight-bridge`.
pub type BridgeResult<T> = Result<T, BridgeError>;
