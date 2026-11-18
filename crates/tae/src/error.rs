//! Structured error types and status code mappings for the `tae` crate.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Structured error codes emitted by `twilight-audio-engine.dll` in `GetLastError` / JSON payloads.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AudioEngineErrorCode {
    OutputOpenFailed,
    OutputDeviceDisconnected,
    OutputRouteSwitchFailed,
    DecodeOpenFailed,
    DecodeReadFailed,
    SeekFailed,
    UnsupportedFormat,
    DspInitFailed,
    ConvolverLoadFailed,
    PipelineError,
    #[serde(untagged)]
    Other(String),
}

impl AudioEngineErrorCode {
    /// Parses a raw error code string returned by the native audio engine.
    #[must_use]
    pub fn from_raw(raw: &str) -> Self {
        match raw.trim() {
            "OUTPUT_OPEN_FAILED" => Self::OutputOpenFailed,
            "OUTPUT_DEVICE_DISCONNECTED" => Self::OutputDeviceDisconnected,
            "OUTPUT_ROUTE_SWITCH_FAILED" => Self::OutputRouteSwitchFailed,
            "DECODE_OPEN_FAILED" => Self::DecodeOpenFailed,
            "DECODE_READ_FAILED" => Self::DecodeReadFailed,
            "SEEK_FAILED" => Self::SeekFailed,
            "UNSUPPORTED_FORMAT" => Self::UnsupportedFormat,
            "DSP_INIT_FAILED" => Self::DspInitFailed,
            "CONVOLVER_LOAD_FAILED" => Self::ConvolverLoadFailed,
            "PIPELINE_ERROR" => Self::PipelineError,
            other => Self::Other(other.to_string()),
        }
    }
}

/// Structured error payload returned by `TAE_GetLastError` or `error` events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EngineErrorInfo {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
}

impl EngineErrorInfo {
    /// Returns the typed `AudioEngineErrorCode` for `self.code`.
    #[must_use]
    pub fn typed_code(&self) -> AudioEngineErrorCode {
        AudioEngineErrorCode::from_raw(&self.code)
    }

    /// Returns true if the structured payload carries a non-empty message or code.
    #[must_use]
    pub fn has_content(&self) -> bool {
        !self.message.trim().is_empty() || !self.code.trim().is_empty()
    }
}

/// Result alias for `tae` operations.
pub type TaeResult<T> = std::result::Result<T, TaeError>;

/// Errors produced by `tae` FFI calls, output routing, DSP orchestration, and helper processes.
#[derive(Debug, Error)]
pub enum TaeError {
    #[error("invalid argument")]
    InvalidArgument,

    #[error("audio engine not initialized")]
    NotInitialized,

    #[error("audio output backend unavailable")]
    BackendUnavailable,

    #[error("internal audio engine error")]
    InternalError,

    #[error("unexpected audio engine status code: {0}")]
    UnknownStatus(i32),

    #[error("native audio engine error (status {status}): {detail}")]
    Native {
        status: i32,
        info: Option<Box<EngineErrorInfo>>,
        detail: String,
    },

    #[error("native call returned a null pointer or missing required output")]
    NullPointer,

    #[error("string contains interior NUL byte: {0}")]
    NulByte(#[from] std::ffi::NulError),

    #[error("native buffer contained invalid UTF-8: {0}")]
    Utf8(#[from] std::str::Utf8Error),

    #[error("JSON serialization or deserialization failed: {0}")]
    Json(#[from] serde_json::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("audio engine operation rejected: {0}")]
    EngineOperation(String),

    #[error(
        "output route transaction failed (rollback={rollback_applied}, safe_stop={safe_stopped}): {reason}"
    )]
    RouteTransactionFailed {
        reason: String,
        rollback_applied: bool,
        safe_stopped: bool,
    },

    #[error("compatible audio output device not found: {0}")]
    DeviceNotFound(String),

    #[error("audio output backend not ready: {0}")]
    BackendNotReady(String),

    #[error("VST3 module blocked by security or quarantine policy: {0}")]
    Vst3Blocked(String),

    #[error("operation cancelled")]
    Cancelled,

    #[error("analysis pool has shut down")]
    PoolShutdown,

    #[error("helper process `{binary}` failed (exit={status:?}): {stderr}")]
    ProcessFailed {
        binary: String,
        status: Option<i32>,
        stderr: String,
    },
}

impl TaeError {
    /// Maps a raw `TAE_Result` status code without extra native detail.
    #[must_use]
    pub fn from_status(status: tae_sys::TAE_Result) -> Self {
        use tae_sys::TAE_Result::*;
        match status {
            TAE_RESULT_INVALID_ARGUMENT => Self::InvalidArgument,
            TAE_RESULT_NOT_INITIALIZED => Self::NotInitialized,
            TAE_RESULT_BACKEND_UNAVAILABLE => Self::BackendUnavailable,
            TAE_RESULT_INTERNAL_ERROR => Self::InternalError,
            TAE_RESULT_OK => Self::UnknownStatus(0),
        }
    }

    /// Maps a raw `TAE_Result` status code with optional structured `EngineErrorInfo`.
    #[must_use]
    pub fn from_status_with_info(
        status: tae_sys::TAE_Result,
        info: Option<EngineErrorInfo>,
    ) -> Self {
        if let Some(info) = info.filter(EngineErrorInfo::has_content) {
            let mut detail = if info.message.is_empty() {
                info.code.clone()
            } else if info.code.is_empty() {
                info.message.clone()
            } else {
                format!("[{}] {}", info.code, info.message)
            };
            if let Some(extra) = info.detail.as_deref().filter(|s| !s.is_empty()) {
                detail.push_str(": ");
                detail.push_str(extra);
            }
            return Self::Native {
                status: status as i32,
                info: Some(Box::new(info)),
                detail,
            };
        }
        Self::from_status(status)
    }
}

/// Converts a raw `TAE_Result` into `TaeResult<()>`, invoking `fetch_info` only on failure.
pub fn status_to_result(
    status: tae_sys::TAE_Result,
    fetch_info: impl FnOnce() -> Option<EngineErrorInfo>,
) -> TaeResult<()> {
    if status == tae_sys::TAE_Result::TAE_RESULT_OK {
        return Ok(());
    }
    Err(TaeError::from_status_with_info(status, fetch_info()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tae_sys::TAE_Result::*;

    #[test]
    fn maps_status_codes_consistently() {
        assert!(matches!(
            TaeError::from_status(TAE_RESULT_INVALID_ARGUMENT),
            TaeError::InvalidArgument
        ));
        assert!(matches!(
            TaeError::from_status(TAE_RESULT_NOT_INITIALIZED),
            TaeError::NotInitialized
        ));
        assert!(matches!(
            TaeError::from_status(TAE_RESULT_BACKEND_UNAVAILABLE),
            TaeError::BackendUnavailable
        ));
        assert!(matches!(
            TaeError::from_status(TAE_RESULT_INTERNAL_ERROR),
            TaeError::InternalError
        ));
    }

    #[test]
    fn maps_native_error_info_when_populated() {
        let info = EngineErrorInfo {
            code: "OUTPUT_OPEN_FAILED".to_string(),
            message: "WASAPI exclusive failed".to_string(),
            detail: Some("AUDCLNT_E_DEVICE_IN_USE".to_string()),
            stage: Some("open".to_string()),
            timestamp: None,
        };
        assert_eq!(info.typed_code(), AudioEngineErrorCode::OutputOpenFailed);
        let err = TaeError::from_status_with_info(TAE_RESULT_BACKEND_UNAVAILABLE, Some(info));
        match err {
            TaeError::Native { status, detail, .. } => {
                assert_eq!(status, TAE_RESULT_BACKEND_UNAVAILABLE as i32);
                assert!(detail.contains("OUTPUT_OPEN_FAILED"));
                assert!(detail.contains("AUDCLNT_E_DEVICE_IN_USE"));
            }
            other => panic!("unexpected variant: {other:?}"),
        }
    }
}
