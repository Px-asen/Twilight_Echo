//! Pure-Rust NetEase Cloud Music protocol gateway, crypto suite, NCBL telemetry,
//! delayed song cache, listening sync, and private cloud drive transfer service.

pub mod cache;
pub mod cloud;
pub mod cloud_panel_io;
mod cloud_provider_routes;
pub mod crypto;
#[cfg(feature="provider-fixtures")] pub mod fixture_media;
pub mod gateway;
pub mod listening;
pub mod ncbl;
