//! Output preferences are receipts for accepted engine routes, not switches that only write JSON.
use super::*;
use crate::settings::SettingsStore;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use tae::types::{AudioDeviceOption, ChannelRouting, OutputBackend, PcmToDsd, alsa_direct};
#[derive(Debug, Clone, PartialEq)]
pub enum OutputChange {
    Backend(OutputBackend),
    BufferFrames(u32),
    Routing(ChannelRouting),
    PcmToDsd(PcmToDsd),
    ExclusiveAutoRelease(bool),
    PlaybackPolicy(String),
    ContinuitySampleRate(u32),
    /// Stored zero-based; the settings page displays channels 1–256.
    AsioChannelStart(u32),
    WasapiPushMode(bool),
    Upmix(UpmixParameter, f64),
}
impl OutputChange {
    fn apply(&self, s: &mut AppSettings) -> CoreResult<()> {
        self.apply_for(s, crate::i18n::AppLocale::ZhCn)
    }
    fn apply_for(&self, s: &mut AppSettings, locale: crate::i18n::AppLocale) -> CoreResult<()> {
        match self {
            Self::Backend(b) => s.audio_output = b.clone(),
            Self::BufferFrames(frames) if *frames <= 32768 => {
                s.audio_output_config.preferred_buffer_size = *frames
            }
            Self::BufferFrames(_) => {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "缓冲区超出可用范围",
                    "Buffer size out of valid range",
                )));
            }
            Self::Routing(mode) => s.audio_output_config.routing_mode = *mode,
            Self::PcmToDsd(mode) => s.audio_output_config.pcm_to_dsd_mode = *mode,
            Self::ExclusiveAutoRelease(on) => s.audio_exclusive_auto_release = *on,
            Self::PlaybackPolicy(value) if matches!(value.as_str(), "bit-perfect-first" | "continuity-first") => {
                s.audio_output_config.device_parameters.insert("playbackPolicy".into(), serde_json::json!(value));
            }
            Self::PlaybackPolicy(_) => {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "未知连续播放策略",
                    "Unknown continuity playback policy",
                )));
            }
            Self::ContinuitySampleRate(value) if matches!(value, 44100 | 48000 | 96000) => {
                s.audio_output_config.device_parameters.insert("continuitySampleRate".into(), serde_json::json!(value));
            }
            Self::ContinuitySampleRate(_) => {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "连续播放采样率仅支持 44100、48000 或 96000 Hz",
                    "Continuity sample rate only supports 44100, 48000, or 96000 Hz",
                )));
            }
            Self::AsioChannelStart(value) if *value <= 255 => {
                s.audio_output_config.device_parameters.insert("asioOutputChannelStart".into(), serde_json::json!(value));
            }
            Self::AsioChannelStart(_) => {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "ASIO 起始通道必须为 1–256",
                    "ASIO start channel must be between 1 and 256",
                )));
            }
            Self::WasapiPushMode(on) => {
                s.audio_output_config.device_parameters.insert("wasapiExclusivePushMode".into(), serde_json::json!(on));
            }
            Self::Upmix(parameter, value) if value.is_finite() => {
                let (min, max, _) = parameter.bounds();
                s.audio_output_config.device_parameters.insert(parameter.key().into(), serde_json::json!(value.clamp(min, max)));
            }
            Self::Upmix(_, _) => {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "上混参数必须是有限数值",
                    "Upmix parameter must be a finite number",
                )));
            }
        }
        Ok(())
    }
    fn accepted(&self, request: &OutputConfig, ack: &OutputConfig) -> bool {
        match self {
            Self::Backend(_) => request.output == ack.output,
            Self::BufferFrames(v) => ack.preferred_buffer_size == *v,
            Self::Routing(v) => ack.routing_mode == *v,
            Self::PcmToDsd(v) => ack.pcm_to_dsd_mode == *v,
            Self::ExclusiveAutoRelease(_) => request.device_parameters.get("releaseExclusiveOnPause")==ack.device_parameters.get("releaseExclusiveOnPause"),
            Self::PlaybackPolicy(_) => request.device_parameters.get("playbackPolicy") == ack.device_parameters.get("playbackPolicy"),
            Self::ContinuitySampleRate(_) => request.device_parameters.get("continuitySampleRate") == ack.device_parameters.get("continuitySampleRate"),
            Self::AsioChannelStart(_) => request.device_parameters.get("asioOutputChannelStart") == ack.device_parameters.get("asioOutputChannelStart"),
            Self::WasapiPushMode(_) => request.device_parameters.get("wasapiExclusivePushMode") == ack.device_parameters.get("wasapiExclusivePushMode"),
            Self::Upmix(parameter, _) => request.device_parameters.get(parameter.key()) == ack.device_parameters.get(parameter.key()),
        }
    }
}
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputChoices {
    pub devices: Vec<AudioDeviceOption>,
    pub backends: Vec<tae::types::BackendCapability>,
    /// The console also shows the native default row (and its advertised capabilities).
    #[serde(skip)]
    pub console_devices: Vec<AudioDeviceOption>,
    /// Cross-backend DSD routing uses the complete inventory from this same read.
    #[serde(skip)]
    pub all_devices: Vec<AudioDeviceOption>,
    pub exclusive_available: bool,
    pub device: String,
    pub exclusive: bool,
    pub warning: Option<String>,
}
pub(super) fn native_config(
    s: &AppSettings,
    device: Option<&str>,
    exclusive: Option<bool>,
) -> CoreResult<OutputConfig> {
    let id = device.unwrap_or(&s.audio_device).to_owned();
    let ex = if s.audio_output == OutputBackend::Alsa {
        let direct = alsa_direct(&id);
        if exclusive.is_some_and(|value| value != direct) {
            return Err(CoreError::invalid_arg("ALSA exclusive mode requires a matching hw: device"));
        }
        direct
    } else {
        exclusive.unwrap_or(s.audio_exclusive_mode)
    };
    let output = match (&s.audio_output, ex) {
        (
            OutputBackend::Wasapi | OutputBackend::WasapiExclusive | OutputBackend::WasapiShared,
            true,
        ) => OutputBackend::WasapiExclusive,
        (OutputBackend::WasapiExclusive | OutputBackend::WasapiShared, false) => {
            OutputBackend::Wasapi
        }
        (OutputBackend::Coreaudio | OutputBackend::CoreaudioExclusive, true) => {
            OutputBackend::CoreaudioExclusive
        }
        (OutputBackend::CoreaudioExclusive, false) => OutputBackend::Coreaudio,
        (OutputBackend::Alsa, _) => OutputBackend::Alsa,
        (b, true) if !b.is_exclusive_capable() => {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                crate::i18n::AppLocale::ZhCn,
                "当前输出后端不支持独占模式",
                "Current output backend does not support exclusive mode",
            )));
        }
        (b, _) => b.clone(),
    };
    let mut config=OutputConfig {
        output,
        exclusive: ex,
        device_id: id.clone(),
        follow_default_device: tae::router::is_default_device_alias(&id),
        ..s.audio_output_config.clone()
    };
    config.device_parameters.insert("releaseExclusiveOnPause".into(), serde_json::json!(s.audio_exclusive_auto_release && ex));
    normalize_advanced_output(&mut config);
    Ok(config)
}
pub(super) fn restore(n: &NativeAudioStack, s: &AppSettings) -> CoreResult<()> {
    restore_for(n, s, crate::i18n::AppLocale::ZhCn)
}
pub(super) fn restore_for(
    n: &NativeAudioStack,
    s: &AppSettings,
    locale: crate::i18n::AppLocale,
) -> CoreResult<()> {
    let desired = native_config(s, None, None).map_err(|e| match e {
        CoreError::InvalidArgument(_) => CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "当前输出后端不支持独占模式",
            "Current output backend does not support exclusive mode",
        )),
        other => other,
    })?;
    if desired != native_config(&AppSettings::default(), None, None)? {
        let is_bridge = matches!(desired.output.as_str(), "bridge-pcm" | "bridge-stream");
        if !is_bridge && !tae::router::is_default_device_alias(&desired.device_id) {
            let saved = options_for(n, s, locale)?;
            if !saved.devices.iter().any(|d| d.id == desired.device_id) {
                return Err(CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "上次选择的输出设备未连接，请重新选择输出设备。",
                        "Previously selected output device is disconnected; please choose another output device.",
                    )
                    .into(),
                ));
            }
        }
        let ack = n.router.apply_output_config(desired.clone())?;
        if ack.committed_config.exclusive != desired.exclusive {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "设备配置没有确认上次保存的独占模式",
                    "Device configuration did not confirm the previously saved exclusive mode",
                )
                .into(),
            ));
        }
    }
    Ok(())
}
fn options_for(
    n: &NativeAudioStack,
    s: &AppSettings,
    locale: crate::i18n::AppLocale,
) -> CoreResult<OutputChoices> {
    let b = match s.audio_output {
        OutputBackend::WasapiExclusive | OutputBackend::WasapiShared => OutputBackend::Wasapi,
        OutputBackend::CoreaudioExclusive => OutputBackend::Coreaudio,
        _ => s.audio_output.clone(),
    };
    let family = |v: &str| {
        v.trim_end_matches("-exclusive")
            .trim_end_matches("-shared")
            .to_ascii_lowercase()
    };
    let caps = n.engine.enumerate_backends()?;
    let mut devices = n.engine.enumerate_devices()?;
    let all_devices = devices.clone();
    let mut console_devices = tae::types::device_options_for_output(&b, &devices);
    let mut console_ids = std::collections::HashSet::new();
    console_devices.retain(|d| !d.id.trim().is_empty() && console_ids.insert(d.id.clone()));
    let default_label = crate::i18n::pick(locale, "系统默认", "System Default");
    // The UI offers the system alias even when a driver enumerates endpoints only.
    // Keep it out of the physical/hotplug inventory and out of ASIO's driver list.
    if !b.is_asio() && !console_devices.iter().any(|d| d.id == "auto") {
        console_devices.insert(0, AudioDeviceOption {
            id: "auto".into(), label: default_label.into(), is_default: true, path_kind: "default".into(),
            dop_support_state: Some("runtime-probed".into()), native_dsd_support_state: Some("unsupported".into()),
            ..Default::default()
        });
    }
    for d in &mut console_devices {
        if d.id == "auto" {
            d.label = default_label.into();
        }
    }

    devices.retain(|d| d.backend.is_empty() || family(&d.backend) == family(b.as_str()));
    let mut ids = std::collections::HashSet::new();
    devices.retain(|d| !tae::router::is_default_device_alias(&d.id) && ids.insert(d.id.clone()));
    let exclusive_available = supports_exclusive_toggle(&b, &caps) && match b {
        OutputBackend::Alsa => alsa_mode_device(&s.audio_device, !alsa_direct(&s.audio_device), &devices).is_some(),
        OutputBackend::Coreaudio => console_devices.iter().any(|d| d.id == s.audio_device && d.supports_hog_mode),
        _ => true,
    };
    Ok(OutputChoices {
        warning: None,
        console_devices,
        all_devices,
        devices,
        device: s.audio_device.clone(),
        exclusive: s.audio_exclusive_mode,
        exclusive_available,
        backends: caps,
    })
}

// Only pair ALSA routes to the same physical endpoint. Never pick the first DAC.
fn alsa_mode_device(id: &str, exclusive: bool, devices: &[AudioDeviceOption]) -> Option<String> {
    let pcm = id.strip_prefix("alsa:").unwrap_or(id);
    let suffix = pcm.strip_prefix("hw:").or_else(|| pcm.strip_prefix("plughw:"))?;
    let target = if exclusive { format!("hw:{suffix}") } else { format!("plughw:{suffix}") };
    devices.iter().find(|d| d.id.strip_prefix("alsa:").unwrap_or(&d.id) == target)
        .map(|d| d.id.clone())
}

fn supports_exclusive_toggle(
    backend: &OutputBackend,
    caps: &[tae::types::BackendCapability],
) -> bool {
    let family = |v: &str| {
        v.trim_end_matches("-exclusive")
            .trim_end_matches("-shared")
            .to_ascii_lowercase()
    };
    matches!(backend, OutputBackend::Wasapi | OutputBackend::Coreaudio | OutputBackend::Alsa)
        && caps
            .iter()
            .any(|c| c.available && family(&c.id) == family(backend.as_str()) && c.supports_exclusive)
}

fn persisted_device_id(
    output: &OutputBackend,
    desired: &str,
    committed_device_id: &str,
) -> String {
    if output.is_asio() && tae::router::is_default_device_alias(desired) {
        committed_device_id.to_string()
    } else {
        desired.to_string()
    }
}
pub(super) struct TestSession {
    engine: tae::Engine,
    file: tempfile::TempPath,
    id: u64,
}
impl Drop for TestSession {
    fn drop(&mut self) {
        let _ = self.engine.stop();
    }
}
impl PlaybackCoordinator {
    pub fn output_choices(&self, settings: &SettingsStore) -> CoreResult<OutputChoices> {
        let locale = settings.resolved_locale();
        let mut v = options_for(
            self.native()
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable")
                            .into(),
                    )
                })?,
            &settings.snapshot(),
            locale,
        )?;
        v.warning = self.route_warning.lock().clone();
        Ok(v)
    }
    pub fn confirm_exclusive(&self, settings: &SettingsStore, exclusive: bool) -> CoreResult<()> {
        let locale = settings.resolved_locale();
        let _lane = self.transport_serial.lock();
        let n = self
            .native()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "音频引擎尚未就绪，请重试",
                        "Audio engine is not ready yet; please retry",
                    )
                    .into(),
                )
            })?;
        let info = n.engine.playback_info()?;
        let held =
            info.state == tae::types::PlaybackState::Playing && !info.output_info.output_released;
        if held && info.output_info.exclusive != exclusive
            || !info.output_info.diagnostics.last_error.trim().is_empty()
            || n.router.committed_config().exclusive != exclusive
            || settings.snapshot().audio_exclusive_mode != exclusive
            || self.route_warning.lock().is_some()
        {
            self.edit_output(settings, None, Some(exclusive))?;
        }
        Ok(())
    }
    pub fn edit_output(
        &self,
        settings: &SettingsStore,
        device: Option<&str>,
        exclusive: Option<bool>,
    ) -> CoreResult<()> {
        self.edit_route(settings, device, exclusive, None)
    }
    /// Changes a slider or selection through the same acknowledged, rollback-safe lane as device switching.
    pub fn edit_output_parameter(
        &self,
        settings: &SettingsStore,
        change: OutputChange,
    ) -> CoreResult<()> {
        self.edit_route(settings, None, None, Some(change))
    }
    fn edit_route(
        &self,
        settings: &SettingsStore,
        device: Option<&str>,
        exclusive: Option<bool>,
        change: Option<OutputChange>,
    ) -> CoreResult<()> {
        let locale = settings.resolved_locale();
        let _lane = self.transport_serial.lock();
        self.stop_output_test();
        let original = settings.snapshot();
        let mut s = original.clone();
        if let Some(c) = &change {
            c.apply_for(&mut s, locale)?;
        }
        let n = self
            .native()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "音频引擎不可用，声音设置未更改",
                        "Audio engine is unavailable; sound settings were not changed",
                    )
                    .into(),
                )
            })?;
        let choices = options_for(n, &s, locale)?;
        if let Some(OutputChange::Backend(b)) = &change {
            if !b.is_desktop_choice() || !choices.backends.iter().any(|c| c.available && c.id == b.as_str()) {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "此平台没有该输出后端",
                    "This output backend is not available on this platform",
                )));
            }
            if *b != original.audio_output {
                let remembered = self.last_device_by_backend.lock().get(b.as_str()).cloned();
                s.audio_device = remembered
                    .filter(|id| choices.devices.iter().any(|d| &d.id == id))
                    .unwrap_or_else(|| "auto".into());
                s.audio_exclusive_mode &= choices.exclusive_available;
            }
        }
        let alsa_target = if s.audio_output == OutputBackend::Alsa {
            exclusive.and_then(|on| alsa_mode_device(device.unwrap_or(&s.audio_device), on, &choices.devices))
        } else { None };
        let device = alsa_target.as_deref().or(device);
        if exclusive == Some(true) && !choices.exclusive_available && alsa_target.is_none() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "当前设备不支持独占模式",
                "Current device does not support exclusive mode",
            )));
        }
        if matches!(change, Some(OutputChange::ExclusiveAutoRelease(_))) && !s.audio_exclusive_mode {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请先开启当前设备的独占模式",
                "Please enable exclusive mode for the current device first",
            )));
        }
        if let Some(id) = device
            && !tae::router::is_default_device_alias(id)
            && !choices.devices.iter().any(|d| d.id == id)
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "设备已断开，请重新选择",
                "Device disconnected; please select another device",
            )));
        }
        let wanted = native_config(&s, device, exclusive).map_err(|e| match e {
            CoreError::InvalidArgument(_) => CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "当前输出后端不支持独占模式",
                "Current output backend does not support exclusive mode",
            )),
            other => other,
        })?;
        let out = n.router.apply_output_config(wanted.clone())?;
        let desired = device.unwrap_or(&s.audio_device);
        let persisted = if change
            .as_ref()
            .is_some_and(|c| !c.accepted(&wanted, &out.committed_config))
        {
            Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "驱动没有确认所请求的输出参数",
                    "Driver did not confirm the requested output parameters",
                )
                .into(),
            ))
        } else if exclusive.is_some_and(|ex| ex != out.committed_config.exclusive) {
            Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "设备配置未确认所选独占模式",
                    "Device configuration did not confirm the selected exclusive mode",
                )
                .into(),
            ))
        } else if device.is_some()
            && !tae::router::is_default_device_alias(desired)
            && out.committed_config.device_id != desired
        {
            Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "设备已更改，未保存替代设备",
                    "Device changed; substitute device was not saved",
                )
                .into(),
            ))
        } else {
            settings
                .try_update(|v| {
                    if v.audio_output_config != original.audio_output_config
                        || v.audio_output != original.audio_output
                        || v.audio_device != original.audio_device
                        || v.audio_exclusive_mode != original.audio_exclusive_mode
                        || v.audio_exclusive_auto_release != original.audio_exclusive_auto_release
                    {
                        return Err(CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "声音设置已变化，请重新读取",
                                "Sound settings changed; please reload",
                            )
                            .into(),
                        ));
                    }
                    let persisted_device =
                        persisted_device_id(&s.audio_output, desired, &out.committed_config.device_id);
                    v.audio_output = s.audio_output.clone();
                    v.audio_exclusive_mode = out.committed_config.exclusive;
                    v.audio_exclusive_auto_release = s.audio_exclusive_auto_release;
                    v.audio_device = persisted_device.clone();
                    v.audio_output_config = OutputConfig {
                        output: v.audio_output.clone(),
                        device_id: persisted_device,
                        ..out.committed_config.clone()
                    };
                    // Derived native policy belongs to audioExclusiveAutoRelease, not the
                    // user/device-specific OutputConfig document (same as the source router).
                    v.audio_output_config.device_parameters.remove("releaseExclusiveOnPause");
                    Ok(())
                })
                .map(|_| ())
        };
        finish_receipt_for(
            persisted,
            || {
                let prior = out.previous_config;
                let ack = n.router.apply_output_config(prior.clone())?;
                if ack.committed_config != prior {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "先前的输出配置未被确认",
                            "Previous output configuration was not confirmed",
                        )
                        .into(),
                    ));
                }
                Ok(())
            },
            || {
                let _ = n.engine.stop();
                *self.route_warning.lock() = Some(
                    crate::i18n::pick(
                        locale,
                        "未能恢复先前的输出，请重新选择设备。",
                        "Failed to restore previous output; please select a device again.",
                    )
                    .into(),
                );
            },
            locale,
        )?;
        if matches!(change, Some(OutputChange::Backend(_))) {
            self.last_device_by_backend
                .lock()
                .insert(original.audio_output.as_str().into(), original.audio_device);
        }
        *self.route_warning.lock() = None;
        Ok(())
    }
    pub fn stop_output_test(&self) {
        let _lane = self.transport_serial.lock();
        drop(self.tone.lock().take())
    }
    pub fn audition_output(
        &self,
        settings: &SettingsStore,
        exclusive: bool,
        cancel: &AtomicBool,
    ) -> CoreResult<bool> {
        let locale = settings.resolved_locale();
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = SERIAL.fetch_add(1, Ordering::Relaxed);
        {
            let _lane = self.transport_serial.lock();
            if cancel.load(Ordering::Acquire) {
                return Ok(false);
            }
            let n = self
                .native()
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(locale, "音频引擎不可用", "Audio engine is unavailable")
                            .into(),
                    )
                })?;
            if n.engine.playback_info()?.state == tae::types::PlaybackState::Playing {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "请先暂停当前歌曲，再试听输出设备",
                        "Pause the current track before testing the output device",
                    )
                    .into(),
                ));
            }
            let vol = self.snapshot().volume;
            if vol <= 0. {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "当前音量为 0，请调整音量后再试听",
                    "Current volume is 0; raise volume before testing",
                )));
            }
            let mut current = self.tone.lock();
            if current.is_some() {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "测试音正在播放，请稍后再试",
                        "Test tone is already playing; please try again shortly",
                    )
                    .into(),
                ));
            }
            let cfg = native_config(&settings.snapshot(), None, Some(exclusive)).map_err(|e| {
                match e {
                    CoreError::InvalidArgument(_) => CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "当前输出后端不支持独占模式",
                        "Current output backend does not support exclusive mode",
                    )),
                    other => other,
                }
            })?;
            let engine = tae::Engine::new()?;
            let mut wav = tempfile::Builder::new()
                .prefix("twilight-output-")
                .suffix(".wav")
                .tempfile()?;
            use std::io::Write;
            wav.write_all(&test_wav())?;
            let test = TestSession {
                engine,
                file: wav.into_temp_path(),
                id,
            };
            test.engine.set_volume(vol.clamp(0., 1.))?;
            test.engine.set_output_backend(&cfg.output)?;
            test.engine.set_output_device(&cfg.device_id)?;
            test.engine.set_output_config(&cfg)?;
            if cancel.load(Ordering::Acquire) {
                return Ok(false);
            }
            let path = test.file.to_string_lossy();
            test.engine.play(&path, 0.)?;
            let ack = test.engine.playback_info()?;
            if ack.state != tae::types::PlaybackState::Playing || ack.source != path {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "音频引擎没有确认测试音已开始，请检查设备后重试",
                        "Audio engine did not confirm test tone started; check device and retry",
                    )
                    .into(),
                ));
            }
            *current = Some(test);
        }
        let start = std::time::Instant::now();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let mut cur = self.tone.lock();
            if cur.as_ref().is_none_or(|s| s.id != id) {
                return Ok(false);
            }
            let stopped = cancel.load(Ordering::Acquire);
            if stopped || start.elapsed() >= std::time::Duration::from_millis(1950) {
                drop(cur.take());
                return Ok(!stopped);
            }
        }
    }
}
fn test_wav() -> Vec<u8> {
    let rate = 48000u32;
    let frames = 86400;
    let bytes = frames * 4;
    let mut w = b"RIFF".to_vec();
    w.extend((bytes + 36u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(rate.to_le_bytes());
    w.extend((rate * 4).to_le_bytes());
    w.extend(4u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend(bytes.to_le_bytes());
    for i in 0..frames {
        let t = i as f64 / rate as f64;
        for (on, hz) in [(0.1, 440.), (0.95, 660.)] {
            let x = t - on;
            let sample = if (0.0..0.65).contains(&x) {
                ((2. * std::f64::consts::PI * hz * x).sin()
                    * 0.063
                    * (x / 0.035).min((0.65 - x) / 0.07).min(1.)
                    * 32767.)
                    .round() as i16
            } else {
                0
            };
            w.extend(sample.to_le_bytes());
        }
    }
    w
}

fn finish_receipt(
    write: CoreResult<()>,
    restore: impl FnOnce() -> CoreResult<()>,
    stop: impl FnOnce(),
) -> CoreResult<()> {
    finish_receipt_for(write, restore, stop, crate::i18n::AppLocale::ZhCn)
}
fn finish_receipt_for(
    write: CoreResult<()>,
    restore: impl FnOnce() -> CoreResult<()>,
    stop: impl FnOnce(),
    locale: crate::i18n::AppLocale,
) -> CoreResult<()> {
    if let Err(e) = write {
        if let Err(rollback) = restore() {
            stop();
            return Err(CoreError::Conflict(match locale {
                crate::i18n::AppLocale::ZhCn => {
                    format!("{e}；恢复输出失败，已停止播放：{rollback}")
                }
                crate::i18n::AppLocale::EnUs => {
                    format!("{e}; failed to restore output, playback stopped: {rollback}")
                }
            }));
        }
        return Err(e);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_persistence_restores_output_or_stops_without_accepting_the_requested_mode() {
        let actions = std::cell::RefCell::new(Vec::new());
        let bad = || CoreError::Conflict("write failed".into());
        assert!(
            finish_receipt(
                Err(bad()),
                || {
                    actions.borrow_mut().push("restore");
                    Ok(())
                },
                || actions.borrow_mut().push("stop")
            )
            .is_err()
        );
        assert_eq!(*actions.borrow(), ["restore"]);
        actions.borrow_mut().clear();
        assert!(
            finish_receipt(
                Err(bad()),
                || {
                    actions.borrow_mut().push("restore");
                    Err(bad())
                },
                || actions.borrow_mut().push("stop")
            )
            .is_err()
        );
        assert_eq!(*actions.borrow(), ["restore", "stop"]);
    }
    #[test]
    fn original_quiet_stereo_notes_and_route_mapping() {
        let w = test_wav();
        assert_eq!(w.len(), 44 + 86400 * 4);
        let mut peaks = [0i16; 2];
        for (i, b) in w[44..].chunks_exact(4).enumerate() {
            for ch in 0..2 {
                let s = i16::from_le_bytes([b[ch * 2], b[ch * 2 + 1]]);
                if (ch == 0 && i >= 36000) || (ch == 1 && i < 45600) {
                    assert_eq!(s, 0)
                }
                peaks[ch] = peaks[ch].max(s.abs());
            }
        }
        assert!(peaks.iter().all(|p| (2050..=2065).contains(p)));
        let mut s = AppSettings::default();
        s.audio_output = OutputBackend::Wasapi;
        assert_eq!(
            native_config(&s, None, Some(true)).unwrap().output,
            OutputBackend::WasapiExclusive
        );
        assert_eq!(
            native_config(&s, None, Some(false)).unwrap().output,
            OutputBackend::Wasapi
        );
    }
}

#[cfg(test)]
mod parameter_tests {
    use super::*;
    #[test]
    fn alsa_direct_is_bound_to_the_selected_pcm_and_release_follows_access() {
        let devices = ["auto", "hw:0,0", "plughw:CARD=DAC,DEV=1", "hw:CARD=DAC,DEV=1"]
            .map(|id| AudioDeviceOption { id: id.into(), backend: "alsa".into(), ..Default::default() });
        assert_eq!(alsa_mode_device("auto", true, &devices), None);
        assert_eq!(alsa_mode_device("hw:0,0", false, &devices), None);
        assert_eq!(alsa_mode_device(&devices[2].id, true, &devices).as_deref(), Some(devices[3].id.as_str()));
        assert_eq!(alsa_mode_device(&devices[3].id, false, &devices).as_deref(), Some(devices[2].id.as_str()));
        let s = AppSettings { audio_output: OutputBackend::Alsa, audio_exclusive_auto_release: true, ..Default::default() };
        assert!(native_config(&s, Some("auto"), Some(true)).is_err());
        let hw = native_config(&s, Some(&devices[3].id), None).unwrap();
        assert!(hw.exclusive && !hw.follow_default_device);
        assert_eq!(hw.device_parameters["releaseExclusiveOnPause"], true);
        let plug = native_config(&s, Some(&devices[2].id), None).unwrap();
        assert!(!plug.exclusive);
        assert_eq!(plug.device_parameters["releaseExclusiveOnPause"], false);
    }

    #[test]
    fn coreaudio_hog_mode_and_shared_keep_the_same_uid() {
        let s = AppSettings { audio_output: OutputBackend::Coreaudio, audio_device: "DAC-UID".into(),
            audio_exclusive_auto_release: true, ..Default::default() };
        let hog = native_config(&s, None, Some(true)).unwrap();
        assert_eq!(hog.output, OutputBackend::CoreaudioExclusive);
        assert_eq!(hog.device_parameters["releaseExclusiveOnPause"], true);
        let shared = native_config(&s, None, Some(false)).unwrap();
        assert_eq!(shared.output, OutputBackend::Coreaudio);
        assert_eq!(shared.device_id, hog.device_id);
        assert_eq!(shared.device_parameters["releaseExclusiveOnPause"], false);
    }
    #[test]
    fn exclusive_release_is_derived_from_saved_intent_and_preserves_device_parameters() {
        let mut settings=AppSettings::default();
        settings.audio_output=OutputBackend::Wasapi;
        settings.audio_output_config.device_parameters.insert("asioOutputChannelStart".into(),serde_json::json!(6));
        OutputChange::ExclusiveAutoRelease(true).apply(&mut settings).unwrap();
        let shared=native_config(&settings,None,Some(false)).unwrap();
        assert_eq!(shared.device_parameters["releaseExclusiveOnPause"],false);
        let exclusive=native_config(&settings,None,Some(true)).unwrap();
        assert_eq!(exclusive.device_parameters["releaseExclusiveOnPause"],true);
        assert_eq!(exclusive.device_parameters["asioOutputChannelStart"],6);
        assert!(!settings.audio_output_config.device_parameters.contains_key("releaseExclusiveOnPause"));
        let change=OutputChange::ExclusiveAutoRelease(true);
        assert!(change.accepted(&exclusive,&exclusive));assert!(!change.accepted(&exclusive,&shared));
        settings.audio_output=OutputBackend::Asio;settings.audio_exclusive_mode=true;
        assert_eq!(native_config(&settings,None,None).unwrap().device_parameters["releaseExclusiveOnPause"],true);
    }
    #[test]
    fn partial_route_edits_preserve_all_other_native_fields_and_require_the_requested_receipt() {
        let old = serde_json::json!({"preferredBufferSize":8192,"routingMode":"stereo-to-5.1","pcmToDsdMode":"dsd512","asioOutputChannelStart":6,"upmixSideGain":0.89,"allowedSampleRates":[48000,96000],"playbackPolicy":"continuity-first"});
        let mut s = AppSettings {
            audio_output_config: serde_json::from_value(old.clone()).unwrap(),
            ..Default::default()
        };
        let before = s.audio_output_config.clone();
        for (change, key, val) in [
            (
                OutputChange::BufferFrames(256),
                "preferredBufferSize",
                serde_json::json!(256),
            ),
            (
                OutputChange::Routing(ChannelRouting::MonoMulti),
                "routingMode",
                serde_json::json!("mono-to-multichannel"),
            ),
            (
                OutputChange::PcmToDsd(PcmToDsd::Dsd128),
                "pcmToDsdMode",
                serde_json::json!("dsd128"),
            ),
        ] {
            s.audio_output_config = before.clone();
            change.apply(&mut s).unwrap();
            let next = native_config(&s, None, None).unwrap();
            let wired = serde_json::to_value(&next).unwrap();
            for (k, v) in old.as_object().unwrap() {
                assert_eq!(&wired[k], if k == key { &val } else { v });
            }
            assert!(change.accepted(&next, &next));
            assert!(!change.accepted(&next, &before));
        }
        assert!(OutputChange::BufferFrames(32769).apply(&mut s).is_err());
    }

    #[test]
    fn asio_backend_disables_exclusive_toggle_and_persists_resolved_driver_id() {
        let caps = vec![
            tae::types::BackendCapability {
                id: "wasapi".into(),
                label: "WASAPI".into(),
                available: true,
                supports_exclusive: false,
                optional: false,
            },
            tae::types::BackendCapability {
                id: "wasapi-exclusive".into(),
                label: "WASAPI Exclusive".into(),
                available: true,
                supports_exclusive: true,
                optional: false,
            },
            tae::types::BackendCapability {
                id: "asio".into(),
                label: "ASIO".into(),
                available: true,
                supports_exclusive: true,
                optional: true,
            },
        ];
        assert!(supports_exclusive_toggle(&OutputBackend::Wasapi, &caps));
        assert!(!supports_exclusive_toggle(&OutputBackend::Asio, &caps));
        assert_eq!(
            persisted_device_id(&OutputBackend::Asio, "auto", "asio:{DRIVER-GUID}"),
            "asio:{DRIVER-GUID}"
        );
        assert_eq!(
            persisted_device_id(&OutputBackend::Wasapi, "auto", "{WASAPI-GUID}"),
            "auto"
        );
    }

    #[cfg(windows)]
    #[test]
    fn cold_start_restore_accepts_bridge_pcm_format_device_without_hardware_enumeration() {
        let dir = tempfile::tempdir().unwrap();
        let db = twilight_db::TwilightDb::open_in_memory().unwrap();
        let engine = Arc::new(tae::Engine::new().unwrap());
        let stack = NativeAudioStack::from_engine(engine.clone());
        let mut s = AppSettings::default();
        s.audio_output = OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();

        restore(&stack, &s).unwrap();
        let committed = stack.router.committed_config();
        assert_eq!(committed.output.as_str(), "bridge-pcm");
        assert_eq!(committed.device_id, "48000/2");
        let info = engine.playback_info().unwrap();
        assert_eq!(info.output_info.actual_backend, "bridge-pcm");

        // PlaybackCoordinator::new cold-start with bridge-pcm + 48000/2 must leave route_warning == None.
        let coord = PlaybackCoordinator::new(
            db,
            Some(NativeAudioStack::from_engine(Arc::new(tae::Engine::new().unwrap()))),
            PlaybackWorkspacePersistence {
                session_path: dir.path().join("playback-session.json"),
                workspace_path: dir.path().join("playback-workspace.json"),
            },
            &s,
        )
        .unwrap();
        assert_eq!(*coord.route_warning.lock(), None);
        assert_eq!(
            coord.native().unwrap().router.committed_config().device_id,
            "48000/2"
        );

        // Disconnected explicit hardware device must still be rejected with NotFound.
        let mut missing = AppSettings::default();
        missing.audio_output = OutputBackend::Wasapi;
        missing.audio_device = "{missing-wasapi-device-guid}".into();
        let err = restore(&stack, &missing).unwrap_err();
        assert!(matches!(err, CoreError::NotFound(_)), "unexpected err: {err:?}");
    }
}
