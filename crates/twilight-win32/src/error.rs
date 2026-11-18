//! Shared error types, UTF-16 helpers, and Win32/COM RAII guards.

use std::ptr::copy_nonoverlapping;

use thiserror::Error;
use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemAlloc, CoUninitialize,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows_core::PWSTR;

#[derive(Debug, Error)]
pub enum Win32Error {
    #[error("Windows API error: {0}")]
    Windows(#[from] windows_core::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("URL parse error: {0}")]
    Url(#[from] url::ParseError),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("operation timed out: {0}")]
    Timeout(String),
    #[error("invalid state: {0}")]
    InvalidState(String),
    #[error("{0}")]
    Message(String),
}

pub type Win32Result<T> = Result<T, Win32Error>;

/// Encodes a UTF-8 string as NUL-terminated UTF-16 code units for Win32/COM APIs.
pub fn to_wide_null(value: &str) -> Vec<u16> {
    let mut wide: Vec<u16> = value.encode_utf16().collect();
    wide.push(0);
    wide
}

/// Converts a NUL-terminated UTF-16 buffer into a Rust `String`.
pub fn wide_buf_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Ensures COM is initialized on the calling thread for STA or already-initialized apartments.
pub struct ComApartmentGuard {
    should_uninitialize: bool,
}

impl ComApartmentGuard {
    pub fn init_sta() -> Win32Result<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self {
                should_uninitialize: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            // Thread already initialized COM in another apartment mode (e.g. MTA).
            Ok(Self {
                should_uninitialize: false,
            })
        } else {
            Err(Win32Error::Windows(windows_core::Error::from(hr)))
        }
    }
}

impl Drop for ComApartmentGuard {
    fn drop(&mut self) {
        if self.should_uninitialize {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// RAII wrapper around Win32 `PROPVARIANT` allocated via `CoTaskMemAlloc` for `VT_LPWSTR`.
pub struct OwnedPropVariant(pub PROPVARIANT);

impl OwnedPropVariant {
    pub fn from_str(value: &str) -> Win32Result<Self> {
        let wide = to_wide_null(value);
        let byte_len = wide
            .len()
            .checked_mul(std::mem::size_of::<u16>())
            .ok_or_else(|| Win32Error::InvalidArgument("string too long".into()))?;
        let mem = unsafe { CoTaskMemAlloc(byte_len) } as *mut u16;
        if mem.is_null() {
            return Err(Win32Error::Message("CoTaskMemAlloc returned null".into()));
        }
        unsafe {
            copy_nonoverlapping(wide.as_ptr(), mem, wide.len());
        }
        let mut pv = PROPVARIANT::default();
        unsafe {
            (*pv.Anonymous.Anonymous).vt = VT_LPWSTR;
            (*pv.Anonymous.Anonymous).Anonymous.pwszVal = PWSTR(mem);
        }
        Ok(Self(pv))
    }

    pub fn as_raw(&self) -> &PROPVARIANT {
        &self.0
    }

    pub fn as_string(&self) -> Option<String> {
        unsafe {
            if self.0.Anonymous.Anonymous.vt != VT_LPWSTR {
                return None;
            }
            let ptr = self.0.Anonymous.Anonymous.Anonymous.pwszVal;
            if ptr.is_null() {
                return None;
            }
            ptr.to_string().ok()
        }
    }
}

impl Drop for OwnedPropVariant {
    fn drop(&mut self) {
        unsafe {
            let _ = PropVariantClear(&mut self.0);
        }
    }
}

/// RAII owner for a Win32 `HICON`.
#[derive(Debug)]
pub struct OwnedIcon(pub HICON);

impl OwnedIcon {
    pub fn handle(&self) -> HICON {
        self.0
    }
}

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.0);
            }
        }
    }
}
