//! Library facade exposing desktop controller, Win32 capture, seed state,
//! and `--screenshot-tour` descriptors to the binary and integration tests.

pub mod capture;
#[cfg(all(test, feature = "visual-tests"))]
mod cover_cache_tests;
pub mod fonts;
#[cfg(feature = "full")]
pub mod portable;
#[cfg(all(feature = "full", unix))]
mod unix_profile;
#[cfg(feature = "full")]
pub mod plugin_island;

#[cfg(feature = "full")]
pub mod app_controller;
#[cfg(feature = "full")]
pub use twilight_nova_studio as nova_studio;
#[cfg(feature = "full")]
pub mod command_palette;
#[cfg(feature = "full")]
pub mod debug_session_controller;
#[cfg(feature = "full")]
mod cover_accent;
#[cfg(feature = "full")]
mod playing_lyrics;
#[cfg(feature="full")]
mod playing_movie;
#[cfg(feature="full")]
use twilight_lyric_editor as lyric_editor;
#[cfg(feature="full")]
mod lyric_deck;
#[cfg(feature="full")]
pub mod provider_library;
#[cfg(feature="full")]
mod playlist_picker;
mod playlist_tools;
#[cfg(feature="full")]
pub mod cloud_library;
#[cfg(feature="full")]
pub mod discovery_pages;
#[cfg(feature="full")]
mod streaming_components;
#[cfg(feature="full")]
pub mod artist_profile_controller;
#[cfg(feature="full")]
pub mod provider_accounts;
#[cfg(feature="full")]
pub mod external_import;
#[cfg(feature="full")] pub mod hifi_profiles;
#[cfg(feature = "full")]
pub mod playing_material;
#[cfg(feature = "full")]
pub mod desktop_session;
#[cfg(feature = "full")]
pub mod desktop_lyrics_preferences;
#[cfg(feature = "full")]
pub mod lyrics_settings;
#[cfg(feature = "full")]
pub mod playback_settings;
#[cfg(feature = "full")]
pub mod library_context;
#[cfg(feature = "full")]
pub mod library_projection;
#[cfg(feature = "full")]
pub mod localization;
#[cfg(feature = "full")]
pub mod navigation_projection;
#[cfg(feature = "full")]
pub mod scan_projection;
#[cfg(feature = "full")]
pub mod screenshot_tour;
#[cfg(feature = "full")]
pub mod search_page;
#[cfg(feature="full")]
mod provider_message;
#[cfg(feature = "full")]
pub mod seed;
