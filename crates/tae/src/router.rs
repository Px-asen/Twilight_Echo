//! Serialized 8-step output routing transactions, hotplug/default-follow handling, and device profiles.

use crate::error::{TaeError, TaeResult};
use crate::ffi::Engine;
use crate::types::{
    AudioDeviceOption, BackendCapability, DitherMode, DsdMode, OutputBackend, OutputConfig,
    OutputInfo, PlaybackInfo, PlaybackState, ResampleMode, device_option_is_asio,
    device_options_for_output,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::thread;
use std::time::{Duration, Instant};

/// Normalized host architecture classification for ASIO x86/x64 disambiguation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DeviceArch {
    X64,
    X86,
    Arm64,
    #[default]
    Unknown,
}

impl DeviceArch {
    /// Parses native device arch strings such as `"x64"`, `"amd64"`, `"x86"`, `"win32"`.
    #[must_use]
    pub fn from_raw(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "x64" | "amd64" | "x86_64" | "64" => Self::X64,
            "x86" | "win32" | "i386" | "32" => Self::X86,
            "arm64" | "aarch64" => Self::Arm64,
            _ => Self::Unknown,
        }
    }

    /// Current host process architecture on Windows/portable targets.
    #[must_use]
    pub const fn host_arch() -> Self {
        if cfg!(target_arch = "x86_64") {
            Self::X64
        } else if cfg!(target_arch = "x86") {
            Self::X86
        } else if cfg!(target_arch = "aarch64") {
            Self::Arm64
        } else {
            Self::Unknown
        }
    }
}

/// Computes a stable cross-session device identifier normalizing volatile endpoint suffixes.
#[must_use]
pub fn stable_audio_device_id(option: &AudioDeviceOption) -> String {
    let backend = if option.backend.trim().is_empty() {
        if device_option_is_asio(option) {
            "asio"
        } else {
            "default"
        }
    } else {
        option.backend.trim()
    };
    let name_or_id = if !option.platform_stable_id.trim().is_empty() {
        option.platform_stable_id.trim()
    } else if !option.id.trim().is_empty() {
        option.id.trim()
    } else if !option.name.trim().is_empty() {
        option.name.trim()
    } else {
        option.label.trim()
    };
    let normalized = name_or_id.to_ascii_lowercase();
    if normalized.starts_with("asio:") || normalized.starts_with("wasapi:") {
        normalized
    } else {
        format!("{backend}:{normalized}")
    }
}

/// Persisted user preference profile bound to a specific output device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceProfile {
    pub stable_id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub backend: Option<OutputBackend>,
    #[serde(default)]
    pub exclusive: Option<bool>,
    #[serde(default)]
    pub dsd_mode: Option<DsdMode>,
    #[serde(default)]
    pub resample_mode: Option<ResampleMode>,
    #[serde(default)]
    pub target_sample_rate: Option<u32>,
    #[serde(default)]
    pub dither: Option<DitherMode>,
    #[serde(default)]
    pub dsp_scene_id: Option<String>,
    #[serde(default)]
    pub auto_apply: bool,
    /// Optional software volume cap `[0.0, 1.0]` preventing accidental ear damage on high-gain DACs.
    #[serde(default)]
    pub volume_ceiling: Option<f64>,
}

/// In-memory & JSON-serializable collection of [`AudioDeviceProfile`]s.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProfileStore {
    profiles: BTreeMap<String, AudioDeviceProfile>,
}

impl DeviceProfileStore {
    /// Creates an empty profile store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces a device profile keyed by `stable_id`.
    pub fn save(&mut self, mut profile: AudioDeviceProfile) {
        if let Some(ceiling) = profile.volume_ceiling {
            profile.volume_ceiling = Some(ceiling.clamp(0.0, 1.0));
        }
        self.profiles.insert(profile.stable_id.clone(), profile);
    }

    /// Removes a profile by `stable_id`, returning it if it existed.
    pub fn remove(&mut self, stable_id: &str) -> Option<AudioDeviceProfile> {
        self.profiles.remove(stable_id)
    }

    /// Looks up the profile matching `option`, checking exact `stable_id` then raw `option.id`.
    #[must_use]
    pub fn match_profile(&self, option: &AudioDeviceOption) -> Option<&AudioDeviceProfile> {
        let stable = stable_audio_device_id(option);
        self.profiles
            .get(&stable)
            .or_else(|| self.profiles.get(&option.id))
            .or_else(|| {
                self.profiles.values().find(|p| {
                    !option.name.is_empty() && p.display_name.eq_ignore_ascii_case(&option.name)
                })
            })
    }

    /// Lists all configured profiles in deterministic key order.
    #[must_use]
    pub fn list(&self) -> Vec<&AudioDeviceProfile> {
        self.profiles.values().collect()
    }

    /// Applies profile overrides onto a base [`OutputConfig`] when `auto_apply` is set.
    #[must_use]
    pub fn apply_to_config(
        &self,
        option: &AudioDeviceOption,
        mut config: OutputConfig,
    ) -> (OutputConfig, Option<AudioDeviceProfile>) {
        let Some(profile) = self.match_profile(option).cloned() else {
            return (config, None);
        };
        if !profile.auto_apply {
            return (config, Some(profile));
        }
        if let Some(backend) = &profile.backend {
            config.output = backend.clone();
        }
        if let Some(exclusive) = profile.exclusive {
            config.exclusive = exclusive;
        }
        if let Some(dsd_mode) = profile.dsd_mode {
            config.dsd_mode = dsd_mode;
        }
        if let Some(resample_mode) = profile.resample_mode {
            config.resample_mode = resample_mode;
        }
        if let Some(rate) = profile.target_sample_rate {
            config.target_sample_rate = rate;
        }
        if let Some(dither) = profile.dither {
            config.dither = dither;
        }
        (config, Some(profile))
    }

    /// Clamps requested `volume` against an optional device profile ceiling.
    #[must_use]
    pub fn clamp_volume(volume: f64, profile: Option<&AudioDeviceProfile>) -> f64 {
        let sanitized = if volume.is_finite() {
            volume.clamp(0.0, 2.0)
        } else {
            1.0
        };
        match profile.and_then(|p| p.volume_ceiling) {
            Some(ceiling) if ceiling.is_finite() => sanitized.min(ceiling.clamp(0.0, 1.0)),
            _ => sanitized,
        }
    }
}

/// Resolution result for picking a concrete openable device for a requested backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedDevice {
    pub backend: OutputBackend,
    pub device_id: String,
    pub option: Option<AudioDeviceOption>,
    pub used_default_fallback: bool,
}

/// Result returned by [`OutputRouter::apply_output_config`].
#[derive(Debug, Clone, PartialEq)]
pub struct OutputRouteOutcome {
    pub previous_config: OutputConfig,
    pub committed_config: OutputConfig,
    pub output_info: OutputInfo,
    pub applied_profile: Option<AudioDeviceProfile>,
    pub effective_volume: f64,
    pub target_ready_ack_ms: u64,
}

/// Decision computed by hotplug / default-device change detection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotplugAction {
    Unchanged,
    FollowDefault { new_device_id: String },
    DeviceRebound { fallback_device_id: String },
    DeviceDisconnected { missing_device_id: String },
}

/// Result of device enumeration compatibility check with WASAPI vs ASIO isolation and x86/x64 filtering.
pub fn resolve_compatible_device(
    requested: &OutputConfig,
    backends: &[BackendCapability],
    devices: &[AudioDeviceOption],
) -> TaeResult<ResolvedDevice> {
    // Resolve symbolic `OutputBackend::Auto` (and legacy `"wasapi-shared"` alias) to a concrete
    // enumerated backend ID (`TwilightAudioEngine.cpp:2390-2409` emits `"wasapi"`, not `"auto"`).
    let effective_backend = if requested.output == OutputBackend::Auto {
        const PREFERRED: [&str; 6] = [
            "wasapi",
            "wasapi-shared",
            "coreaudio",
            "pipewire",
            "pulse",
            "alsa",
        ];
        PREFERRED
            .iter()
            .find_map(|pref| {
                backends
                    .iter()
                    .find(|b| b.available && b.id.eq_ignore_ascii_case(pref))
                    .map(|b| OutputBackend::from_wire(&b.id))
            })
            .or_else(|| {
                backends
                    .iter()
                    .find(|b| b.available && !b.id.eq_ignore_ascii_case("asio"))
                    .or_else(|| backends.iter().find(|b| b.available))
                    .map(|b| OutputBackend::from_wire(&b.id))
            })
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    OutputBackend::Wasapi
                } else {
                    requested.output.clone()
                }
            })
    } else if requested.output == OutputBackend::WasapiShared
        && !backends
            .iter()
            .any(|b| b.id.eq_ignore_ascii_case("wasapi-shared"))
        && backends.iter().any(|b| b.id.eq_ignore_ascii_case("wasapi"))
    {
        OutputBackend::Wasapi
    } else {
        requested.output.clone()
    };

    // Reject unavailable explicit backend when enumerated capabilities say it is unavailable.
    if effective_backend != OutputBackend::Auto && effective_backend != OutputBackend::Null {
        if let Some(cap) = backends
            .iter()
            .find(|b| b.id.eq_ignore_ascii_case(effective_backend.as_str()))
        {
            if !cap.available {
                return Err(TaeError::BackendNotReady(format!(
                    "backend `{}` is unavailable",
                    effective_backend
                )));
            }
        }
    }

    // Bridge device IDs describe a negotiated wire format, never a local hardware endpoint.
    // Selecting a system-default device here would replace e.g. `48000/2` with a WASAPI ID.
    if matches!(effective_backend.as_str(), "bridge-pcm" | "bridge-stream") {
        return Ok(ResolvedDevice {
            backend: effective_backend,
            device_id: requested.device_id.clone(),
            option: None,
            used_default_fallback: false,
        });
    }
    let pool = device_options_for_output(&effective_backend, devices);
    if effective_backend == OutputBackend::Alsa && requested.exclusive
        && !crate::types::alsa_direct(&requested.device_id)
    {
        return Err(TaeError::BackendNotReady("ALSA exclusive output requires hw:".into()));
    }
    if effective_backend == OutputBackend::CoreaudioExclusive
        && pool.iter().any(|d| d.id == requested.device_id && !d.supports_hog_mode)
    {
        return Err(TaeError::BackendNotReady("CoreAudio device does not support Hog Mode".into()));
    }
    let host_arch = DeviceArch::host_arch();

    // Exact ID match within compatible backend slice (preferring matching host arch if duplicated).
    if !requested.device_id.trim().is_empty() && requested.device_id != "default" {
        let mut matches: Vec<&AudioDeviceOption> = pool
            .iter()
            .filter(|d| d.id == requested.device_id)
            .collect();
        if !matches.is_empty() {
            matches.sort_by_key(|d| usize::from(DeviceArch::from_raw(&d.arch) != host_arch));
            let picked = matches[0].clone();
            return Ok(ResolvedDevice {
                backend: effective_backend,
                device_id: picked.id.clone(),
                option: Some(picked),
                used_default_fallback: false,
            });
        }
        if !is_default_device_alias(&requested.device_id)
            && matches!(effective_backend, OutputBackend::Alsa | OutputBackend::CoreaudioExclusive | OutputBackend::Coreaudio)
        {
            return Err(TaeError::DeviceNotFound(requested.device_id.clone()));
        }
        // WASAPI can enumerate "auto" directly; ASIO must resolve it to a concrete driver below.
        if effective_backend.is_asio() && !is_default_device_alias(&requested.device_id) {
            return Err(TaeError::DeviceNotFound(format!(
                "ASIO driver `{}` not present",
                requested.device_id
            )));
        }
    }

    // Only automatic ASIO requests may select another driver.
    if effective_backend.is_asio() {
        let arch_match = pool
            .iter()
            .find(|d| {
                let arch = DeviceArch::from_raw(&d.arch);
                arch == DeviceArch::Unknown || arch == host_arch
            })
            .or_else(|| pool.first())
            .cloned()
            .ok_or_else(|| TaeError::DeviceNotFound("no compatible ASIO drivers found".into()))?;
        return Ok(ResolvedDevice {
            backend: effective_backend,
            device_id: arch_match.id.clone(),
            option: Some(arch_match),
            used_default_fallback: true,
        });
    }

    // Shared/exclusive WASAPI or Auto backend: follow default or pick first active endpoint.
    if let Some(default_dev) = pool
        .iter()
        .find(|d| d.is_default)
        .or_else(|| pool.first())
        .cloned()
    {
        return Ok(ResolvedDevice {
            backend: effective_backend,
            device_id: default_dev.id.clone(),
            option: Some(default_dev),
            used_default_fallback: !requested.device_id.is_empty(),
        });
    }

    // Allow symbolic "default" / empty device on Null or headless hosts.
    Ok(ResolvedDevice {
        backend: effective_backend,
        device_id: requested.device_id.clone(),
        option: None,
        used_default_fallback: false,
    })
}

/// Returns true if `device_id` represents an automatic/default endpoint alias.
#[must_use]
pub fn is_default_device_alias(device_id: &str) -> bool {
    let trimmed = device_id.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("auto")
        || trimmed.eq_ignore_ascii_case("default")
}

/// Checks whether live [`PlaybackInfo`] satisfies Step 6 ACK parity with
/// `src/core/audio/outputRouter.ts:645-681`.
pub fn verify_output_ready_ack(
    target: &OutputConfig,
    info: &PlaybackInfo,
    target_option: Option<&AudioDeviceOption>,
    previous: Option<&PlaybackInfo>,
) -> Result<(), String> {
    let diag_err = info.output_info.diagnostics.last_error.trim();
    if !diag_err.is_empty() {
        return Err(diag_err.to_string());
    }

    let expected_state = previous.map_or(info.state, |p| p.state);
    if expected_state == PlaybackState::Stopped {
        return Ok(());
    }

    let actual_backend = if !info.output_info.actual_backend.trim().is_empty() {
        info.output_info.actual_backend.as_str()
    } else if !info.actual_backend.trim().is_empty() {
        info.actual_backend.as_str()
    } else {
        info.output_info.backend.as_str()
    };

    let actual_device = if !info.output_info.actual_device_name.trim().is_empty() {
        info.output_info.actual_device_name.as_str()
    } else {
        info.output_device.as_str()
    };
    let actual_device_id = info.output_info.actual_device_id.trim();

    let actual_device_matches = if is_default_device_alias(&target.device_id) {
        true
    } else if !actual_device_id.is_empty() {
        actual_device_id == target.device_id
    } else if matches!(target.output.as_str(), "bridge-pcm" | "bridge-stream") {
        // Bridge publishes a human-readable device name and keeps its negotiated ID
        // in outputDevice. Require both that ID and the observed wire rate/channels.
        let mut format = target.device_id.split('/');
        info.output_device == target.device_id
            && format.next().and_then(|s| s.parse::<u32>().ok()) == Some(info.output_info.actual_sample_rate)
            && format.next().and_then(|s| s.parse::<u32>().ok()) == Some(info.output_info.actual_channels)
    } else {
        actual_device == target.device_id
            || target_option.is_some_and(|opt| {
                (!opt.label.is_empty() && actual_device == opt.label)
                    || (!opt.name.is_empty() && actual_device == opt.name)
            })
    };

    let released_pause = info.state == PlaybackState::Paused && info.output_info.output_released;
    let dsd_route = info.output_info.diagnostics.dsd_route_override_active;
    let access_matches = match target.output {
        OutputBackend::Alsa => info.output_info.exclusive == crate::types::alsa_direct(&target.device_id),
        OutputBackend::CoreaudioExclusive => info.output_info.exclusive,
        OutputBackend::Coreaudio => !info.output_info.exclusive,
        _ => true,
    };

    let route_matches = if released_pause {
        info.output_backend
            .eq_ignore_ascii_case(target.output.as_str())
            && (is_default_device_alias(&target.device_id)
                || info.output_device == target.device_id)
    } else {
        (actual_backend.eq_ignore_ascii_case(target.output.as_str()) && actual_device_matches && access_matches)
            || dsd_route
    };

    let session_preserved = previous.is_none_or(|prev| {
        info.state == prev.state && (prev.source.is_empty() || info.source == prev.source)
    });

    if !route_matches || !session_preserved {
        return Err(format!(
            "target output route `{}`/`{}` not ready (actualBackend=`{}`, actualDeviceId=`{}`, state={:?})",
            target.output, target.device_id, actual_backend, actual_device_id, info.state
        ));
    }

    Ok(())
}

struct RouterState {
    committed_config: OutputConfig,
    known_devices: Vec<AudioDeviceOption>,
    last_default_id: String,
    profiles: DeviceProfileStore,
    desired_volume: f64,
}

/// Coordinates serialized 8-step output routing transactions, rollback, hotplug recovery, and profiles.
pub struct OutputRouter {
    engine: Engine,
    tx_lock: Mutex<()>,
    state: Mutex<RouterState>,
    ack_timeout: Duration,
}

impl OutputRouter {
    /// Creates an [`OutputRouter`] wrapping `engine` with default profile storage.
    #[must_use]
    pub fn new(engine: Engine) -> Self {
        Self {
            engine,
            tx_lock: Mutex::new(()),
            state: Mutex::new(RouterState {
                committed_config: OutputConfig::default(),
                known_devices: Vec::new(),
                last_default_id: String::new(),
                profiles: DeviceProfileStore::new(),
                desired_volume: 1.0,
            }),
            ack_timeout: Duration::from_millis(600),
        }
    }

    /// Overrides the target-ready ACK settle timeout (primarily for testing).
    pub fn set_ack_timeout(&mut self, timeout: Duration) {
        self.ack_timeout = timeout;
    }

    /// Returns a snapshot of the last committed [`OutputConfig`].
    #[must_use]
    pub fn committed_config(&self) -> OutputConfig {
        self.state.lock().committed_config.clone()
    }

    /// Upserts a device profile and persists it in memory.
    pub fn save_device_profile(&self, profile: AudioDeviceProfile) {
        self.state.lock().profiles.save(profile);
    }

    /// Removes a device profile by `stable_id`.
    pub fn remove_device_profile(&self, stable_id: &str) -> Option<AudioDeviceProfile> {
        self.state.lock().profiles.remove(stable_id)
    }

    /// Lists all configured device profiles.
    #[must_use]
    pub fn list_device_profiles(&self) -> Vec<AudioDeviceProfile> {
        self.state
            .lock()
            .profiles
            .list()
            .into_iter()
            .cloned()
            .collect()
    }

    /// Sets user desired software volume, clamping against any active device profile ceiling.
    pub fn set_desired_volume(&self, volume: f64) -> TaeResult<f64> {
        let mut st = self.state.lock();
        let desired = volume.clamp(0., 2.);
        let active_profile = st
            .known_devices
            .iter()
            .find(|d| d.id == st.committed_config.device_id)
            .or_else(|| {
                is_default_device_alias(&st.committed_config.device_id)
                    .then(|| st.known_devices.iter().find(|d| d.is_default))
                    .flatten()
            })
            .and_then(|d| st.profiles.match_profile(d));
        let effective = DeviceProfileStore::clamp_volume(desired, active_profile);
        self.engine.set_volume(effective)?;
        st.desired_volume = desired;
        Ok(effective)
    }

    /// Executes the serialized 8-step output routing transaction:
    /// `prepare -> validate -> mute -> backend -> device/config -> targetReady ACK -> commit -> unmute`.
    pub fn apply_output_config(&self, requested: OutputConfig) -> TaeResult<OutputRouteOutcome> {
        let _tx_guard = self.tx_lock.lock();
        self.apply_output_config_locked(requested)
    }

    /// Configuration precedes DSP and native lifetime locks, matching ordinary route edits.
    pub fn recover_engine(&self,requested:OutputConfig,dsp:&crate::DspOrchestrator,maintenance:impl FnOnce()->TaeResult<()>)->TaeResult<()> {
        let _tx=self.tx_lock.lock();
        let mut maintenance_error=None;
        dsp.recover_engine(|| {
            self.engine.restart_with(||{maintenance_error=maintenance().err();Ok(())})?;
            self.apply_output_config_locked(requested)?;
            Ok(())
        })?;
        if let Some(error)=maintenance_error {return Err(error);}
        Ok(())
    }

    fn apply_output_config_locked(&self, requested:OutputConfig)->TaeResult<OutputRouteOutcome> {

        // Step 1: prepare
        let previous_playback = self.engine.playback_info()?;
        let was_muted = previous_playback.volume <= 1.0e-6;
        let previous_config = self.state.lock().committed_config.clone();

        // Step 2: validate & resolve device + auto-apply device profile
        let requested_alias = is_default_device_alias(&requested.device_id);
        let backends = self.engine.enumerate_backends()?;
        let devices = self.engine.enumerate_devices()?;
        let resolved = resolve_compatible_device(&requested, &backends, &devices)?;

        let mut target_config = requested;
        target_config.output = resolved.backend.clone();
        target_config.device_id = resolved.device_id.clone();

        let (target_config, applied_profile, desired_volume) = {
            let st = self.state.lock();
            let (cfg, prof) = match &resolved.option {
                Some(opt) => st.profiles.apply_to_config(opt, target_config),
                None => (target_config, None),
            };
            (cfg, prof, st.desired_volume)
        };

        // Re-validate in case auto-applied profile changed backend or exclusivity.
        let resolved = resolve_compatible_device(&target_config, &backends, &devices)?;
        let mut target_config = target_config;
        target_config.output = resolved.backend.clone();
        if target_config.output.is_asio() {
            target_config.device_id = resolved.device_id.clone();
            target_config.follow_default_device = false;
        } else if requested_alias && target_config.follow_default_device {
            target_config.device_id = "auto".to_string();
        } else {
            target_config.device_id = resolved.device_id.clone();
        }

        // Step 3: mute before device teardown/open
        if !was_muted {
            let _ = self.engine.set_volume(0.0);
        }

        // Steps 4..=6: backend -> device & config -> targetReady ACK
        let started = Instant::now();
        let route_result: Result<(OutputInfo, u64), String> = (|| {
            // Step 4: backend
            self.engine
                .set_output_backend(&target_config.output)
                .map_err(|e| format!("SetOutputBackend failed: {e}"))?;

            // Step 5: device & config
            if !target_config.device_id.is_empty() {
                self.engine
                    .set_output_device(&target_config.device_id)
                    .map_err(|e| format!("SetOutputDevice failed: {e}"))?;
            }
            self.engine
                .set_output_config(&target_config)
                .map_err(|e| format!("SetOutputConfig failed: {e}"))?;

            // Step 6: verify-target-ready ACK
            let deadline = started + self.ack_timeout;
            loop {
                let pb = self
                    .engine
                    .playback_info()
                    .map_err(|e| format!("PlaybackInfo ACK poll failed: {e}"))?;
                match verify_output_ready_ack(
                    &target_config,
                    &pb,
                    resolved.option.as_ref(),
                    Some(&previous_playback),
                ) {
                    Ok(()) => {
                        let elapsed_ms = started.elapsed().as_millis() as u64;
                        return Ok((pb.output_info, elapsed_ms));
                    }
                    Err(reason) => {
                        if Instant::now() >= deadline {
                            return Err(reason);
                        }
                        thread::sleep(Duration::from_millis(15));
                    }
                }
            }
        })();

        let (output_info, ack_ms) = match route_result {
            Ok(ok) => ok,
            Err(reason) => {
                // Rollback & safe-stop
                let safe_stopped = if previous_playback.state == PlaybackState::Playing {
                    self.engine.pause().is_ok()
                } else {
                    false
                };
                let restore_vol = if was_muted { 0.0 } else { desired_volume };
                let rollback_ok = self.rollback_to(&previous_config, restore_vol);
                return Err(TaeError::RouteTransactionFailed {
                    reason,
                    rollback_applied: rollback_ok,
                    safe_stopped,
                });
            }
        };

        // Step 7: commit
        let effective_volume =
            DeviceProfileStore::clamp_volume(desired_volume, applied_profile.as_ref());

        {
            let mut st = self.state.lock();
            st.committed_config = target_config.clone();
            st.known_devices = devices.clone();
            st.last_default_id = devices
                .iter()
                .find(|d| d.is_default)
                .map(|d| d.id.clone())
                .unwrap_or_default();
        }

        // Step 8: unmute (or preserve muted state at clamped volume)
        let target_vol = if was_muted { 0.0 } else { effective_volume };
        self.engine.set_volume(target_vol)?;

        Ok(OutputRouteOutcome {
            previous_config,
            committed_config: target_config,
            output_info,
            applied_profile,
            effective_volume,
            target_ready_ack_ms: ack_ms,
        })
    }

    fn rollback_to(&self, previous: &OutputConfig, restore_volume: f64) -> bool {
        let ok = self.engine.set_output_backend(&previous.output).is_ok()
            && (previous.device_id.is_empty()
                || self.engine.set_output_device(&previous.device_id).is_ok())
            && self.engine.set_output_config(previous).is_ok();
        let _ = self.engine.set_volume(restore_volume);
        ok
    }

    /// Evaluates hotplug/default endpoint changes against the currently committed route.
    pub fn evaluate_hotplug(&self, current_devices: &[AudioDeviceOption]) -> HotplugAction {
        let mut st = self.state.lock();
        let (action, new_default) =
            compute_hotplug_action(&st.committed_config, &st.last_default_id, current_devices);
        st.known_devices = current_devices.to_vec();
        if !new_default.is_empty() {
            st.last_default_id = new_default;
        }
        action
    }

    /// Refreshes device inventory and automatically re-routes when [`Self::evaluate_hotplug`] warrants it.
    pub fn sync_hotplug(&self) -> TaeResult<HotplugAction> {
        let current_devices = self.engine.enumerate_devices()?;
        let action = self.evaluate_hotplug(&current_devices);
        match &action {
            HotplugAction::FollowDefault { new_device_id } => {
                let mut next = self.committed_config();
                if next.output.is_asio() {
                    next.device_id = new_device_id.clone();
                    next.follow_default_device = false;
                } else {
                    next.device_id = "auto".to_string();
                    next.follow_default_device = true;
                }
                self.apply_output_config(next)?;
            }
            HotplugAction::DeviceRebound { fallback_device_id } => {
                let mut next = self.committed_config();
                next.device_id = fallback_device_id.clone();
                next.follow_default_device = false;
                self.apply_output_config(next)?;
            }
            HotplugAction::Unchanged | HotplugAction::DeviceDisconnected { .. } => {}
        }
        Ok(action)
    }
}

/// Pure hotplug / default-device change decision function.
#[must_use]
pub fn compute_hotplug_action(
    committed: &OutputConfig,
    prev_default: &str,
    current_devices: &[AudioDeviceOption],
) -> (HotplugAction, String) {
    if matches!(
        committed.output.as_str(),
        "bridge-pcm" | "bridge-stream" | "null"
    ) {
        return (HotplugAction::Unchanged, prev_default.to_string());
    }
    let compatible = device_options_for_output(&committed.output, current_devices);
    let new_default = compatible
        .iter()
        .find(|d| d.is_default)
        .map(|d| d.id.clone())
        .unwrap_or_default();

    let ids: HashSet<&str> = compatible.iter().map(|d| d.id.as_str()).collect();
    let current_exists = if committed.output.is_asio() {
        !is_default_device_alias(&committed.device_id)
            && ids.contains(committed.device_id.as_str())
    } else {
        is_default_device_alias(&committed.device_id) || ids.contains(committed.device_id.as_str())
    };

    let action = if !current_exists {
        let host_arch = DeviceArch::host_arch();
        let fallback = if committed.output.is_asio() {
            compatible
                .iter()
                .find(|d| {
                    let arch = DeviceArch::from_raw(&d.arch);
                    arch == DeviceArch::Unknown || arch == host_arch
                })
                .or_else(|| compatible.first())
        } else {
            compatible
                .iter()
                .find(|d| d.is_default)
                .or_else(|| compatible.first())
        };
        if let Some(fallback) = fallback {
            HotplugAction::DeviceRebound {
                fallback_device_id: fallback.id.clone(),
            }
        } else {
            HotplugAction::DeviceDisconnected {
                missing_device_id: committed.device_id.clone(),
            }
        }
    } else if committed.follow_default_device
        && !committed.output.is_asio()
        && !new_default.is_empty()
        && new_default != prev_default
        && committed.device_id != new_default
    {
        HotplugAction::FollowDefault {
            new_device_id: new_default.clone(),
        }
    } else {
        HotplugAction::Unchanged
    };
    (action, new_default)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bridge_negotiation_is_not_replaced_by_hardware_and_ack_checks_observed_format() {
        let target=OutputConfig{output:OutputBackend::from_wire("bridge-pcm"),device_id:"48000/2".into(),..Default::default()};
        let hardware=vec![AudioDeviceOption{id:"speakers".into(),backend:"wasapi".into(),is_default:true,..Default::default()}];
        let resolved=resolve_compatible_device(&target,&[],&hardware).unwrap();
        assert_eq!(resolved.device_id,"48000/2");assert!(resolved.option.is_none());
        let mut info=PlaybackInfo{state:PlaybackState::Paused,output_device:"48000/2".into(),..Default::default()};
        info.output_info.actual_backend="bridge-pcm".into();info.output_info.actual_sample_rate=48000;info.output_info.actual_channels=2;
        assert!(verify_output_ready_ack(&target,&info,None,None).is_ok());
        info.output_info.actual_sample_rate=44100;
        assert!(verify_output_ready_ack(&target,&info,None,None).is_err());
        info.output_info.actual_sample_rate=48000;info.output_device="44100/2".into();
        assert!(verify_output_ready_ack(&target,&info,None,None).is_err());
    }

    fn sample_devices() -> Vec<AudioDeviceOption> {
        vec![
            AudioDeviceOption {
                id: "wasapi:spk".into(),
                name: "Speakers (Realtek)".into(),
                backend: "wasapi-shared".into(),
                is_default: true,
                active: true,
                ..Default::default()
            },
            AudioDeviceOption {
                id: "wasapi:dac".into(),
                name: "USB DAC".into(),
                backend: "wasapi-shared".into(),
                supports_exclusive: true,
                active: true,
                ..Default::default()
            },
            AudioDeviceOption {
                id: "asio:FiiO ASIO".into(),
                name: "FiiO ASIO".into(),
                backend: "asio".into(),
                path_kind: "asio".into(),
                arch: "x64".into(),
                supports_native_dsd: Some(true),
                active: true,
                ..Default::default()
            },
        ]
    }

    #[test]
    fn unix_exclusive_routes_require_the_right_device_and_confirmed_access() {
        for (backend, id) in [(OutputBackend::CoreaudioExclusive, "usb:uid"), (OutputBackend::Alsa, "hw:1,0")] {
            let request = OutputConfig { output: backend.clone(), device_id: id.into(), exclusive: true,
                dsd_route_enabled: true, ..Default::default() };
            let mut option = AudioDeviceOption { id: id.into(), backend: backend.family().into(), ..Default::default() };
            assert!(resolve_compatible_device(&request, &[], &[]).is_err());
            if backend == OutputBackend::CoreaudioExclusive {
                assert!(resolve_compatible_device(&request, &[], &[option.clone()]).is_err());
                option.supports_hog_mode = true;
            }
            assert!(resolve_compatible_device(&request, &[], &[option]).is_ok());
            let mut info = PlaybackInfo { state: PlaybackState::Playing, ..Default::default() };
            info.output_info.actual_backend = backend.to_string();
            info.output_info.actual_device_id = id.into();
            assert!(verify_output_ready_ack(&request, &info, None, None).is_err());
            info.output_info.exclusive = true;
            assert!(verify_output_ready_ack(&request, &info, None, None).is_ok());
        }
    }

    #[test]
    fn resolve_compatible_device_separates_wasapi_and_asio() {
        let devices = sample_devices();
        let req_wasapi = OutputConfig {
            output: OutputBackend::WasapiShared,
            device_id: "asio:FiiO ASIO".into(),
            ..Default::default()
        };
        let resolved = resolve_compatible_device(&req_wasapi, &[], &devices).unwrap();
        assert_eq!(resolved.device_id, "wasapi:spk");
        assert!(resolved.used_default_fallback);

        let req_asio = OutputConfig {
            output: OutputBackend::Asio,
            device_id: "asio:FiiO ASIO".into(),
            ..Default::default()
        };
        let resolved_asio = resolve_compatible_device(&req_asio, &[], &devices).unwrap();
        assert_eq!(resolved_asio.device_id, "asio:FiiO ASIO");
        assert!(!resolved_asio.used_default_fallback);

        let missing_asio = OutputConfig {
            output: OutputBackend::Asio,
            device_id: "asio:NonExistent".into(),
            ..Default::default()
        };
        assert!(matches!(
            resolve_compatible_device(&missing_asio, &[], &devices),
            Err(TaeError::DeviceNotFound(_))
        ));
    }

    #[test]
    fn asio_auto_resolves_to_a_real_driver_when_switching_from_wasapi() {
        let mut devices = sample_devices();
        devices.push(AudioDeviceOption {
            id: "auto".into(),
            backend: "wasapi".into(),
            is_default: true,
            ..Default::default()
        });
        for alias in ["auto", "default", "", " AUTO "] {
            let request = OutputConfig {
                output: OutputBackend::Asio,
                device_id: alias.into(),
                ..Default::default()
            };
            let resolved = resolve_compatible_device(&request, &[], &devices).unwrap();
            assert_eq!(resolved.device_id, "asio:FiiO ASIO");
            assert!(resolved.used_default_fallback);
        }

        devices.retain(|d| !device_option_is_asio(d));
        let request = OutputConfig {
            output: OutputBackend::Asio,
            device_id: "auto".into(),
            ..Default::default()
        };
        assert!(matches!(
            resolve_compatible_device(&request, &[], &devices),
            Err(TaeError::DeviceNotFound(_))
        ));
    }

    #[test]
    fn target_ready_ack_respects_pause_dsd_route_and_device_parity() {
        let target = OutputConfig {
            output: OutputBackend::WasapiExclusive,
            device_id: "wasapi:dac".into(),
            exclusive: true,
            ..Default::default()
        };
        let mut paused_info = PlaybackInfo {
            state: PlaybackState::Paused,
            output_backend: "wasapi-exclusive".into(),
            output_device: "wasapi:dac".into(),
            ..Default::default()
        };
        paused_info.output_info.output_released = true;
        assert!(verify_output_ready_ack(&target, &paused_info, None, None).is_ok());

        let dsd_route_target = OutputConfig {
            dsd_route_enabled: true,
            ..target.clone()
        };
        let mut dsd_info = PlaybackInfo {
            state: PlaybackState::Playing,
            ..Default::default()
        };
        dsd_info.output_info.diagnostics.dsd_route_override_active = true;
        assert!(verify_output_ready_ack(&dsd_route_target, &dsd_info, None, None).is_ok());

        let mut playing_match = PlaybackInfo {
            state: PlaybackState::Playing,
            source: "C:/song.flac".into(),
            ..Default::default()
        };
        playing_match.output_info.actual_backend = "wasapi-exclusive".into();
        playing_match.output_info.actual_device_id = "wasapi:dac".into();
        assert!(
            verify_output_ready_ack(&target, &playing_match, None, Some(&playing_match)).is_ok()
        );

        let mut failed_info = playing_match.clone();
        failed_info.output_info.diagnostics.last_error = "AUDCLNT_E_DEVICE_IN_USE".into();
        assert!(
            verify_output_ready_ack(&target, &failed_info, None, Some(&playing_match)).is_err()
        );
    }

    #[test]
    fn device_profile_applies_settings_and_clamps_volume_ceiling() {
        let mut store = DeviceProfileStore::new();
        let dev = AudioDeviceOption {
            id: "wasapi:dac".into(),
            name: "USB DAC".into(),
            backend: "wasapi-exclusive".into(),
            ..Default::default()
        };
        store.save(AudioDeviceProfile {
            stable_id: stable_audio_device_id(&dev),
            display_name: "USB DAC".into(),
            backend: Some(OutputBackend::WasapiExclusive),
            exclusive: Some(true),
            dsd_mode: Some(DsdMode::Dop),
            resample_mode: None,
            target_sample_rate: Some(192_000),
            dither: Some(DitherMode::NoiseShaped),
            dsp_scene_id: Some("dac-reference".into()),
            auto_apply: true,
            volume_ceiling: Some(0.65),
        });
        let (cfg, prof) = store.apply_to_config(&dev, OutputConfig::default());
        assert_eq!(cfg.output, OutputBackend::WasapiExclusive);
        assert!(cfg.exclusive);
        assert_eq!(cfg.dsd_mode, DsdMode::Dop);
        assert_eq!(cfg.target_sample_rate, 192_000);
        assert_eq!(cfg.dither, DitherMode::NoiseShaped);
        assert!((DeviceProfileStore::clamp_volume(0.95, prof.as_ref()) - 0.65).abs() < 1e-9);
    }

    #[test]
    fn hotplug_detects_disconnect_rebind_and_default_follow() {
        let devs = sample_devices();
        let committed = OutputConfig {
            output: OutputBackend::WasapiShared,
            device_id: "wasapi:dac".into(),
            follow_default_device: true,
            ..Default::default()
        };
        // Unplug DAC -> rebound to default speakers
        let remaining = vec![devs[0].clone(), devs[2].clone()];
        let (act, _) = compute_hotplug_action(&committed, "wasapi:spk", &remaining);
        assert_eq!(
            act,
            HotplugAction::DeviceRebound {
                fallback_device_id: "wasapi:spk".into()
            }
        );

        // Windows default moves to USB DAC while on speakers
        let switched_default = vec![
            AudioDeviceOption {
                is_default: false,
                ..devs[0].clone()
            },
            AudioDeviceOption {
                is_default: true,
                ..devs[1].clone()
            },
        ];
        let on_spk = OutputConfig {
            device_id: "wasapi:spk".into(),
            ..committed
        };
        let (follow_act, new_def) =
            compute_hotplug_action(&on_spk, "wasapi:spk", &switched_default);
        assert_eq!(new_def, "wasapi:dac");
        assert_eq!(
            follow_act,
            HotplugAction::FollowDefault {
                new_device_id: "wasapi:dac".into()
            }
        );
    }

    #[test]
    fn hotplug_preserves_auto_for_non_asio_and_promotes_asio_auto() {
        let devs = sample_devices();
        let wasapi_auto = OutputConfig {
            output: OutputBackend::Wasapi,
            device_id: "auto".into(),
            follow_default_device: true,
            ..Default::default()
        };
        let switched_default = vec![
            AudioDeviceOption {
                is_default: false,
                ..devs[0].clone()
            },
            AudioDeviceOption {
                is_default: true,
                ..devs[1].clone()
            },
        ];
        let (act, _) = compute_hotplug_action(&wasapi_auto, "wasapi:spk", &switched_default);
        assert_eq!(
            act,
            HotplugAction::FollowDefault {
                new_device_id: "wasapi:dac".into()
            }
        );

        let asio_auto = OutputConfig {
            output: OutputBackend::Asio,
            device_id: "auto".into(),
            follow_default_device: false,
            ..Default::default()
        };
        let (asio_act, _) = compute_hotplug_action(&asio_auto, "", &devs);
        assert_eq!(
            asio_act,
            HotplugAction::DeviceRebound {
                fallback_device_id: "asio:FiiO ASIO".into()
            }
        );
    }

    #[test]
    fn hotplug_ignores_virtual_bridge_and_null_backends() {
        let devs = sample_devices();
        for (backend, device_id) in [
            ("bridge-pcm", "48000/2"),
            ("bridge-stream", "48000/2"),
            ("null", "default"),
        ] {
            let committed = OutputConfig {
                output: OutputBackend::from_wire(backend),
                device_id: device_id.into(),
                follow_default_device: false,
                ..Default::default()
            };
            let (act, def) = compute_hotplug_action(&committed, "wasapi:spk", &devs);
            assert_eq!(act, HotplugAction::Unchanged, "backend={backend}");
            assert_eq!(def, "wasapi:spk");
        }
    }
}
