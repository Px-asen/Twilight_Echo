//! Unified domain state, playback/queue/DSP orchestrator, and library services.

pub use tae;
pub use twilight_bridge;
pub use twilight_db;
pub use twilight_media;
pub use twilight_network;
pub use twilight_plugins;

#[derive(Debug, Clone)]
pub struct CoreRuntimeInfo {
    pub app_version: &'static str,
    pub audio_engine_version: &'static str,
}

impl Default for CoreRuntimeInfo {
    fn default() -> Self {
        Self {
            app_version: env!("CARGO_PKG_VERSION"),
            audio_engine_version: tae::engine_version(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_info_reads_audio_engine_version() {
        let info = CoreRuntimeInfo::default();
        assert!(!info.audio_engine_version.is_empty());
        assert_ne!(info.audio_engine_version, "unknown");
    }
}
