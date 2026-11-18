//! Safe, idiomatic Rust abstractions over `tae-sys`.

use std::ffi::CStr;
use thiserror::Error;

pub use tae_sys::TAE_Result;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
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
}

pub type TaeResult<T> = Result<T, TaeError>;

impl TaeError {
    pub fn from_raw(result: TAE_Result) -> TaeResult<()> {
        match result {
            TAE_Result::TAE_RESULT_OK => Ok(()),
            TAE_Result::TAE_RESULT_INVALID_ARGUMENT => Err(Self::InvalidArgument),
            TAE_Result::TAE_RESULT_NOT_INITIALIZED => Err(Self::NotInitialized),
            TAE_Result::TAE_RESULT_BACKEND_UNAVAILABLE => Err(Self::BackendUnavailable),
            TAE_Result::TAE_RESULT_INTERNAL_ERROR => Err(Self::InternalError),
        }
    }
}

/// Returns the static version string exported by `twilight-audio-engine.dll`.
pub fn engine_version() -> &'static str {
    let ptr = unsafe { tae_sys::TAE_GetVersion() };
    if ptr.is_null() {
        return "unknown";
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .unwrap_or("invalid-utf8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_engine_version_is_populated() {
        let ver = engine_version();
        assert!(!ver.is_empty());
        assert_ne!(ver, "unknown");
    }
}
