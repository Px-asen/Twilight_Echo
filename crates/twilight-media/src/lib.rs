//! Twilight Echo media, tagging, CUE, duplicate detection, lyrics,
//! external playlist, and personal backup engine.

pub mod atomic_json;
pub mod audio_formats;
pub mod backup;
pub mod cue;
pub mod duplicates;
pub mod error;
pub mod lyrics;
mod mp4_store_ids;
pub mod playlists;
pub mod tag_writer;
pub mod tags;

use serde::{Deserialize, Serialize};

pub use error::{MediaError, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaTrackSummary {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
}
