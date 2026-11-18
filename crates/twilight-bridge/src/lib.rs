//! Twilight Audio Bridge multi-device discovery, PCM/DoP/DSD streaming, and clock sync.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgePeerInfo {
    pub peer_id: String,
    pub display_name: String,
    pub protocol_version: u32,
}
