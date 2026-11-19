//! Library facade exposing desktop controller, Win32 capture, seed state,
//! and `--screenshot-tour` descriptors to the binary and integration tests.

pub mod capture;

#[cfg(feature = "full")]
pub mod app_controller;
#[cfg(feature = "full")]
pub mod screenshot_tour;
#[cfg(feature = "full")]
pub mod seed;
