use serde::{Deserialize, Serialize};
pub const SMTC_TIMELINE_EPSILON_SECONDS: f64 = 0.25;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[repr(i32)]
pub enum SmtcRepeatMode {
    #[default]
    None = 0,
    Track = 1,
    List = 2,
}

impl SmtcRepeatMode {
    pub fn from_raw(value: i32) -> Self {
        match value {
            1 => Self::Track,
            2 => Self::List,
            _ => Self::None,
        }
    }

    pub fn from_play_mode(mode: &str) -> Self {
        match mode {
            "repeat" => Self::Track,
            "listLoop" | "list-loop" => Self::List,
            _ => Self::None,
        }
    }

    pub fn to_play_mode(self) -> &'static str {
        match self {
            Self::None => "sequential",
            Self::Track => "repeat",
            Self::List => "listLoop",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SmtcButton {
    Play,
    Pause,
    Next,
    Previous,
    Stop,
    FastForward,
    Rewind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SmtcEvent {
    #[cfg(unix)] Toggle,
    #[cfg(unix)] SeekBy { delta_seconds: f64 },
    #[cfg(unix)] Volume { volume: f64 },
    #[cfg(unix)] Raise,
    #[cfg(unix)] Quit,
    Button { button: SmtcButton },
    Position { position_seconds: f64 },
    Shuffle { shuffle: bool },
    Repeat { auto_repeat_mode: SmtcRepeatMode },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmtcUpdate {
    pub enabled: bool,
    pub has_track: bool,
    pub is_playing: bool,
    pub is_loading: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub shuffle: bool,
    pub auto_repeat_mode: SmtcRepeatMode,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub playback_rate: f64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub track_number: u32,
    pub cover_uri: String,
}

impl Default for SmtcUpdate {
    fn default() -> Self {
        Self {
            enabled: true,
            has_track: false,
            is_playing: false,
            is_loading: false,
            can_next: false,
            can_previous: false,
            shuffle: false,
            auto_repeat_mode: SmtcRepeatMode::None,
            position_seconds: 0.0,
            duration_seconds: 0.0,
            playback_rate: 1.0,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            album_artist: String::new(),
            track_number: 0,
            cover_uri: String::new(),
        }
    }
}

impl SmtcUpdate {
    /// Whole-second signature mirroring `windowsSmtcUpdateSignature` so high-frequency sub-second
    /// progress ticks that don't move the whole-second SMTC timeline avoid crossing to the STA thread.
    pub fn dedup_signature(&self, play_mode: &str, queue_len: usize, track_id: &str) -> String {
        let pos = if self.position_seconds.is_finite() {
            self.position_seconds.max(0.0).floor() as u64
        } else {
            0
        };
        let dur = if self.duration_seconds.is_finite() {
            self.duration_seconds.max(0.0).floor() as u64
        } else {
            0
        };
        format!(
            "{}\x01{track_id}\x01{}\x01{}\x01{}\x01{}\x01{}\x01{}\x01{}\x01{}\x01{play_mode}\x01{:.3}\x01{queue_len}\x01{pos}\x01{dur}",
            if self.enabled { 1 } else { 0 },
            self.title,
            self.artist,
            self.album,
            self.album_artist,
            self.track_number,
            self.cover_uri,
            if self.is_playing { 1 } else { 0 },
            if self.is_loading { 1 } else { 0 },
            self.playback_rate,
        )
    }

    pub(crate) fn metadata_key(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}",
            self.title,
            self.artist,
            self.album,
            self.album_artist,
            self.track_number,
            self.cover_uri
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMediaNativeStatus {
    pub supported: bool,
    pub active: bool,
    pub last_error: Option<String>,
}
pub fn can_navigate_system_media_queue(has_track: bool, queue_length: usize) -> bool {
    has_track && queue_length > 0
}
