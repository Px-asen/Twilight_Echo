//! Unified error types for `twilight-media`.

use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, MediaError>;

#[derive(Debug)]
pub struct PersistentJsonCorruptDetails {
    pub label: String,
    pub file_path: PathBuf,
    pub backup_path: PathBuf,
    pub primary_error: String,
    pub backup_error: String,
    pub corrupt_copy_path: Option<PathBuf>,
    pub corrupt_backup_copy_path: Option<PathBuf>,
}

#[derive(Debug, Error)]
pub enum MediaError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("{} is corrupt and no valid backup is available ({})", .0.label, .0.file_path.display())]
    PersistentJsonCorrupt(Box<PersistentJsonCorruptDetails>),

    #[error("{0}")]
    InvalidInput(String),

    #[error("{0}")]
    LimitExceeded(String),

    #[error("Encoding error: {0}")]
    Encoding(String),

    #[error("Audio tag error ({path}): {message}")]
    Tag { path: PathBuf, message: String },

    #[error("Tag write error: {0}")]
    TagWrite(String),

    #[error("CUE error: {0}")]
    Cue(String),

    #[error("Playlist error: {0}")]
    Playlist(String),

    #[error("Lyrics error: {0}")]
    Lyrics(String),

    #[error("Crypto error: {0}")]
    Crypto(String),

    #[error("XML parse error: {0}")]
    Xml(String),

    #[error("Backup validation error: {0}")]
    Backup(String),
}
