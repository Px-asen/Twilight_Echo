//! Safe, idiomatic Rust abstractions over `twilight-audio-engine.dll` (`tae-sys`).
//!
//! Covers:
//! - RAII native [`Engine`], [`BridgeReceiver`], and [`AutoMixCancel`] handles
//! - Non-reentrant async event channels & single-OS-thread probe/fill FFI wrappers
//! - Reaper-safe [`InputProvider`] / [`SeekableInputStream`] custom decode bridge
//! - 8-step serialized [`OutputRouter`], hotplug/default-follow state, and [`DeviceProfileStore`]
//! - Unified DSP graph [`DspOrchestrator`] (17 node types, OPRA, scenes) & equal-loudness [`DspAuditionManager`]
//! - Bounded `1..=4` [`AudioAnalysisPool`], EBU R128 [`LoudnessAnalysisCache`], [`LibraryLoudnessManager`],
//!   and demand-counted [`VisualizationTap`]
//! - [`Vst3CatalogService`] + helper CLI wrappers (`twilight-asio-helper`, `twilight-vst3-scanner`, `twilight-vst3-host`)
//! - 6-step [`TwilightAutoMixCoordinator`] + Demucs stem verification & runtime wrapper

pub mod analysis;
pub mod automix;
pub mod dsp;
pub mod error;
pub mod ffi;
pub mod router;
pub mod types;
pub mod vst3;

pub use analysis::{
    AnalysisOutput, AnalysisPoolConfig, AnalysisPriority, AnalysisTask, AudioAnalysisPool,
    FAILURE_COOLDOWN, LOUDNESS_CACHE_CAPACITY, LibraryLoudnessGroupResult, LibraryLoudnessManager,
    LoudnessAnalysisCache, LoudnessAnalysisManager, LoudnessBatchProgress, LoudnessCacheKeyInput,
    MAX_POOL_WORKERS, VisualizationLease, VisualizationTap, build_loudness_cache_key,
    current_loudness_algorithm_version, decode_waveform_peaks_base64,
    refresh_queue_replay_gain_tags, validate_loudness_groups,
};
pub use automix::{
    AUTOMIX_WINDOW_CACHE_CAPACITY, AutoMixPipelineOutcome, AutoMixStemDetector,
    AutoMixStemRuntimeStatus, AutoMixStemService, AutoMixWindowCache, AutoMixWindowCacheEntry,
    ModelLockArtifact, ModelLockManifest, STEM_HASH_BUFFER_BYTES, TwilightAutoMixCoordinator,
    auto_mix_boundary_starts, stream_sha256_256kib, validate_safe_runtime_path,
    verify_model_lock_manifest,
};
pub use dsp::{
    AUDITION_MAX_PASSES, AUDITION_MAX_TRUE_PEAK_DB, AUDITION_TOLERANCE_LU, AuditionBranch,
    AuditionStatus, DspAuditionManager, DspOrchestrator, DspScene, OpraProfile,
    merge_opra_equalizer, normalize_and_materialize_graph, sanitize_audition_equalizer_graph,
};
pub use error::{AudioEngineErrorCode, EngineErrorInfo, TaeError, TaeResult};
pub use ffi::{
    AutoMixCancel, BridgeReceiver, BridgeReceiverInfo, Engine, EngineEvent, EngineEventKind,
    InputProvider, MemoryInputStream, PulledBridgePcm, RenderedPcmSegment, SeekableInputStream,
    native_engine_version,
};
pub use router::{
    AudioDeviceProfile, DeviceArch, DeviceProfileStore, HotplugAction, OutputRouteOutcome,
    OutputRouter, ResolvedDevice, compute_hotplug_action, is_default_device_alias,
    resolve_compatible_device, stable_audio_device_id, verify_output_ready_ack,
};
pub use types::*;
pub use vst3::{
    ASIO_HELPER_EXE, HelperSelfTestResult, VST3_HOST_EXE, VST3_SCANNER_EXE, Vst3CatalogService,
    Vst3ParameterDescriptor, Vst3PluginEntry, locate_helper_binary, run_helper_command,
    run_helper_self_test, sha256_file_hex,
};

/// Returns the version string exported by `twilight-audio-engine.dll`.
#[must_use]
pub fn engine_version() -> &'static str {
    ffi::native_engine_version()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_native_engine_version() {
        assert!(!engine_version().is_empty());
    }
}
