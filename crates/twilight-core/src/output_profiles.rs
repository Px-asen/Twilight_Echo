//! Device-bound, named output presets. A successful native route, DSP, safe
//! volume and durable settings commit form one transaction on the output lane.
use super::*;
use crate::{
    device_profile_settings::{NamedProfile, ProfileProcessing, ProfileSettings},
    settings::SettingsStore,
};
use std::collections::{BTreeMap, BTreeSet};
use tae::types::{AudioDeviceOption, BackendCapability};
#[derive(Clone, Debug)]
pub struct ProfileSnapshot {
    pub state: ProfileSettings,
    pub current: NamedProfile,
    pub devices: Vec<AudioDeviceOption>,
    pub scenes: Vec<(String, String)>,
    pub unavailable: BTreeMap<String, String>,
    pub warning: String,
}

#[cfg(test)]
mod dsd_profile_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_dsd_device_disables_apply_until_it_returns_without_losing_profile() {
        let mut profile: NamedProfile = serde_json::from_value(json!({
            "version":1,"id":"strict-dsd","name":"DSD DAC","stableDeviceId":"main-stable",
            "backend":"wasapi","autoApply":true,
            "processing":{"dsdRoute":{"enabled":true,"backend":"asio","device":"asio:dsd",
                "applyToPcmToDsd":false,"strictPassthrough":true}}
        })).unwrap();
        profile.validate().unwrap();
        let original = profile.clone();
        let main = AudioDeviceOption {
            id: "main-device".into(), platform_stable_id: "main-stable".into(),
            backend: "wasapi".into(), ..Default::default()
        };
        let dsd = AudioDeviceOption {
            id: "asio:dsd".into(), platform_stable_id: "dsd-stable".into(),
            backend: "asio".into(), ..Default::default()
        };
        let caps = vec![BackendCapability { id:"wasapi".into(), ..Default::default() }];
        let settings = AppSettings::default();
        let missing = unavailable_reason(&profile, std::slice::from_ref(&main), &caps, &settings, crate::i18n::AppLocale::ZhCn)
            .unwrap();
        assert_eq!(missing, "DSD 独立路由设备未连接");
        let mut snapshot = ProfileSnapshot {
            state: ProfileSettings { named:vec![profile.clone()], ..Default::default() },
            current: profile.clone(), devices:vec![main.clone()], scenes:vec![],
            unavailable:BTreeMap::from([(profile.id.clone(),missing)]), warning:String::new(),
        };
        assert_eq!(snapshot.on_attach(&BTreeSet::new()).unwrap(), None);
        snapshot.devices.push(dsd);
        assert_eq!(device_for(&profile, &snapshot.devices, &caps, &settings, crate::i18n::AppLocale::ZhCn).unwrap().id, main.id);
        snapshot.unavailable.clear();
        assert_eq!(snapshot.on_attach(&BTreeSet::new()).unwrap().as_deref(), Some("strict-dsd"));
        assert_eq!(snapshot.state.named, vec![original]);

        // An empty DSD device inherits the primary route, while a disabled route
        // retains its saved disconnected device without blocking a PCM profile.
        for route in [
            json!({"enabled":true,"backend":"","device":"","strictPassthrough":true}),
            json!({"enabled":false,"backend":"asio","device":"missing"}),
        ] {
            profile.processing.dsd_route = route;
            assert_eq!(device_for(&profile, std::slice::from_ref(&main), &caps, &settings, crate::i18n::AppLocale::ZhCn).unwrap().id, main.id);
        }
    }
}
pub fn stable(d: &AudioDeviceOption) -> &str {
    if d.id.is_empty() || tae::is_default_device_alias(&d.id) {
        return "";
    }
    if d.platform_stable_id.trim().is_empty() {
        &d.id
    } else {
        d.platform_stable_id.trim()
    }
}
pub fn matching<'a>(
    p: &NamedProfile,
    devices: &'a [AudioDeviceOption],
) -> Vec<&'a AudioDeviceOption> {
    let options = tae::types::device_options_for_output(&p.backend, devices);
    let ids: BTreeSet<_> = options.iter().map(|v| v.id.as_str()).collect();
    devices
        .iter()
        .filter(|d| ids.contains(d.id.as_str()) && stable(d) == p.stable_device_id)
        .collect()
}
fn family(s: &str) -> &str {
    s.trim_end_matches("-exclusive").trim_end_matches("-shared")
}
fn device_for<'a>(
    p: &NamedProfile,
    devices: &'a [AudioDeviceOption],
    caps: &[BackendCapability],
    s: &AppSettings,
    locale: crate::i18n::AppLocale,
) -> CoreResult<&'a AudioDeviceOption> {
    if !caps
        .iter()
        .any(|c| c.available && family(&c.id) == family(p.backend.as_str()))
    {
        return Err(CoreError::Conflict(
            crate::i18n::pick(
                locale,
                "当前平台不支持该档案的输出后端",
                "Current platform does not support this profile's output backend",
            )
            .into(),
        ));
    }
    let matched = matching(p, devices);
    let target = match matched.as_slice() {
        [] => {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "绑定设备未连接，当前输出保持不变",
                    "Bound device is disconnected; current output unchanged",
                )
                .into(),
            ));
        }
        [v] => *v,
        _ => {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "稳定设备 ID 对应多个设备，无法自动选择",
                    "Stable device ID matches multiple devices; cannot auto-select",
                )
                .into(),
            ));
        }
    };
    if p.backend == tae::OutputBackend::Coreaudio && p.exclusive_mode && !target.supports_hog_mode {
        return Err(CoreError::Conflict(crate::i18n::pick(locale,
            "绑定设备不支持 Hog Mode 独占", "The bound device does not support Hog Mode").into()));
    }
    if p.dsp_scene_id
        .as_ref()
        .is_some_and(|id| !s.dsp_scenes.iter().any(|s| &s.id == id))
    {
        return Err(CoreError::NotFound(
            crate::i18n::pick(
                locale,
                "引用的 DSP 场景已删除",
                "Referenced DSP scene has been deleted",
            )
            .into(),
        ));
    }
    let route = p.processing.route();
    if route.enabled && !route.device.is_empty()
        && !devices.iter().any(|device| device.id == route.device)
    {
        return Err(CoreError::NotFound(
            crate::i18n::pick(
                locale,
                "DSD 独立路由设备未连接",
                "The separate DSD output device is disconnected",
            )
            .into(),
        ));
    }
    Ok(target)
}

/// Resolve profile availability against one observed device/capability inventory.
/// This query never changes the output route or the saved profile.
pub fn unavailable_reason(
    profile: &NamedProfile,
    devices: &[AudioDeviceOption],
    capabilities: &[BackendCapability],
    settings: &AppSettings,
    locale: crate::i18n::AppLocale,
) -> Option<String> {
    device_for(profile, devices, capabilities, settings, locale)
        .err()
        .map(|error| match error {
            CoreError::NotFound(message) | CoreError::Conflict(message)
            | CoreError::InvalidArgument(message) => message,
            error => error.to_string(),
        })
}
impl ProfileSnapshot {
    pub fn attached(&self) -> BTreeSet<String> {
        self.devices
            .iter()
            .filter(|d| !stable(d).is_empty())
            .map(|d| format!("{}\0{}", family(&d.backend), stable(d)))
            .collect()
    }
    pub fn on_attach(&self, previous: &BTreeSet<String>) -> CoreResult<Option<String>> {
        self.on_attach_for(previous, crate::i18n::AppLocale::ZhCn)
    }
    pub fn on_attach_for(
        &self,
        previous: &BTreeSet<String>,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<Option<String>> {
        let now = self.attached();
        let mut matches = self.state.named.iter().filter(|p| {
            let k = format!("{}\0{}", family(p.backend.as_str()), p.stable_device_id);
            p.auto_apply
                && !previous.contains(&k)
                && now.contains(&k)
                && !self.unavailable.contains_key(&p.id)
        });
        let first = matches.next();
        if matches.next().is_some() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "多个设备档案同时匹配，请手动选择要应用的档案",
                    "Multiple device profiles matched; please choose one manually",
                )
                .into(),
            ));
        }
        Ok(first.map(|v| v.id.clone()))
    }
}
pub enum ProfileEdit {
    Save(Box<NamedProfile>),
    Remove(String),
    Apply(String),
}
impl PlaybackCoordinator {
    pub fn output_profiles(&self, settings: &SettingsStore) -> ProfileSnapshot {
        let locale = settings.resolved_locale();
        let s = settings.snapshot();
        let n = self.native();
        let read = n
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(
                        locale,
                        "音频引擎尚未就绪",
                        "Audio engine is not ready yet",
                    )
                    .into(),
                )
            })
            .and_then(|n| {
                Ok((
                    n.engine.enumerate_devices()?,
                    n.engine.enumerate_backends()?,
                    n.engine.playback_info()?.output_info.actual_device_id,
                ))
            });
        let (devices, caps, actual, warning) = match read {
            Ok((d, c, a)) => (d, c, a, String::new()),
            Err(e) => (vec![], vec![], String::new(), e.to_string()),
        };
        let selected = if tae::is_default_device_alias(&s.audio_device) {
            actual.as_str()
        } else {
            &s.audio_device
        };
        let device = devices.iter().find(|d| d.id == selected);
        let rack = n.map(|s| s.dsp.rack_state());
        let current = NamedProfile {
            version: 1,
            id: "current".into(),
            name: device
                .map_or(
                    crate::i18n::pick(locale, "当前输出", "Current Output"),
                    |d| &d.label,
                )
                .into(),
            stable_device_id: device.map_or("", stable).into(),
            backend: s.audio_output.clone(),
            exclusive_mode: s.audio_exclusive_mode,
            output_config: s.audio_output_config.clone(),
            volume_ceiling: s.audio_device_profiles.volume_ceiling,
            output_stage: rack
                .as_ref()
                .map(|r| r.graph.output_stage.clone())
                .or_else(|| s.audio_device_profiles.output_stage_override.clone())
                .unwrap_or_default(),
            processing: ProfileProcessing::from_current(
                rack.as_ref().map_or(&s.audio_processing, |r| &r.processing),
                &s.audio_output_config,
            ),
            dsp_scene_id: s.dsp_pinned_scene_id.clone(),
            auto_apply: false,
        };
        let unavailable = s
            .audio_device_profiles
            .named
            .iter()
            .filter_map(|p| {
                unavailable_reason(p, &devices, &caps, &s, locale)
                    .map(|reason| (p.id.clone(), reason))
            })
            .collect();
        ProfileSnapshot {
            state: s.audio_device_profiles,
            current,
            devices,
            scenes: s.dsp_scenes.into_iter().map(|s| (s.id, s.name)).collect(),
            unavailable,
            warning,
        }
    }
    pub fn edit_profile(
        &self,
        settings: &SettingsStore,
        expected: &ProfileSettings,
        edit: ProfileEdit,
    ) -> CoreResult<ProfileSnapshot> {
        let locale = settings.resolved_locale();
        let lane = self.transport_serial.lock();
        let old = settings.snapshot();
        if &old.audio_device_profiles != expected {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "档案已被修改，请刷新后重试",
                    "Profile has been modified; refresh and retry",
                )
                .into(),
            ));
        }
        if let ProfileEdit::Apply(id) = edit {
            let p = expected
                .named
                .iter()
                .find(|p| p.id == id)
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(locale, "设备档案不存在", "Device profile not found")
                            .into(),
                    )
                })?;
            let n = self
                .native()
                .ok_or_else(|| {
                    CoreError::NotFound(
                        crate::i18n::pick(
                            locale,
                            "音频引擎尚未就绪",
                            "Audio engine is not ready yet",
                        )
                        .into(),
                    )
                })?;
            let devices = n.engine.enumerate_devices()?;
            let caps = n.engine.enumerate_backends()?;
            let target = device_for(p, &devices, &caps, &old, locale)?;
            let previous = n.router.committed_config();
            let oldrack = n.dsp.rack_state();
            let mut desired = old.clone();
            desired.audio_output = p.backend.clone();
            desired.audio_device = target.id.clone();
            desired.audio_exclusive_mode = p.exclusive_mode;
            desired.audio_output_config = p.output_config.clone();
            let mut processing = oldrack.processing.clone();
            p.processing
                .merge(&mut processing, &mut desired.audio_output_config);
            let mut graph = p
                .dsp_scene_id
                .as_ref()
                .and_then(|id| old.dsp_scenes.iter().find(|s| &s.id == id))
                .map(|s| s.graph.clone())
                .unwrap_or_else(|| oldrack.graph.clone());
            graph.output_stage = p.output_stage.clone();
            let config = super::output_edit::native_config(
                &desired,
                Some(&target.id),
                Some(p.exclusive_mode),
            )?;
            self.stop_output_test();
            let previous_gain = *self.gain.lock();
            let gain = previous_gain.for_profile(p.volume_ceiling);
            // Cap before exposing a new DAC. Never restore high gain on an unconfirmed route.
            n.router.set_desired_volume(gain.effective())?;
            let outcome = (|| -> CoreResult<()> {
                let ack = n.router.apply_output_config(config.clone())?;
                if ack.committed_config.device_id != config.device_id
                    || ack.committed_config.output != config.output
                    || ack.committed_config.exclusive != config.exclusive
                {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "硬件未确认档案要求的输出，已取消应用",
                            "Hardware did not confirm the output required by the profile; apply cancelled",
                        )
                        .into(),
                    ));
                }
                n.dsp.apply_state(processing.clone(), graph.clone(), true)?;
                let live = n.engine.enumerate_devices()?;
                let live_caps = n.engine.enumerate_backends()?;
                device_for(p, &live, &live_caps, &settings.snapshot(), locale)?;
                settings.try_update(|s| {
                    if s.audio_device_profiles != *expected
                        || s.audio_output != old.audio_output
                        || s.audio_device != old.audio_device
                        || s.audio_output_config != old.audio_output_config
                        || s.dsp_pinned_scene_id != old.dsp_pinned_scene_id
                        || s.dsp_rack_graph != old.dsp_rack_graph
                    {
                        return Err(CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "输出或档案已变化，请重新选择",
                                "Output or profile changed; please select again",
                            )
                            .into(),
                        ));
                    }
                    s.audio_output = p.backend.clone();
                    s.audio_device = target.id.clone();
                    s.audio_exclusive_mode = p.exclusive_mode;
                    s.audio_output_config = ack.committed_config.clone();
                    s.audio_output_config.device_parameters.remove("releaseExclusiveOnPause");
                    s.audio_processing = processing.clone();
                    s.dsp_rack_graph = Some(graph.clone());
                    s.dsp_pinned_scene_id = p.dsp_scene_id.clone();
                    s.software_volume = gain.level;
                    s.audio_device_profiles.volume_ceiling = p.volume_ceiling;
                    s.audio_device_profiles.output_stage_override = Some(p.output_stage.clone());
                    s.audio_device_profiles.active_profile_id = Some(p.id.clone());
                    Ok(())
                })?;
                Ok(())
            })();
            if let Err(cause) = outcome {
                let restored = n
                    .router
                    .apply_output_config(previous.clone())
                    .is_ok_and(|r| r.committed_config == previous)
                    && n.dsp
                        .apply_state(oldrack.processing, oldrack.graph, true)
                        .is_ok();
                if restored
                    && n.router
                        .set_desired_volume(previous_gain.effective())
                        .is_ok()
                {
                    return Err(cause);
                }
                let _ = n.engine.stop();
                *self.route_warning.lock() = Some(
                    crate::i18n::pick(
                        locale,
                        "先前输出未能恢复，已停止播放；请重新选择设备。",
                        "Failed to restore previous output and playback stopped; please select a device again.",
                    )
                    .into(),
                );
                return Err(CoreError::Conflict(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("{cause}；恢复未确认，已停止播放"),
                    crate::i18n::AppLocale::EnUs => {
                        format!("{cause}; recovery unconfirmed, playback stopped")
                    }
                }));
            }
            *self.gain.lock() = gain;
            n.dsp.pin_scene(p.dsp_scene_id.clone());
            *self.route_warning.lock() = None;
        } else {
            settings.try_update(move |s| {
                let state = &mut s.audio_device_profiles;
                if state != expected {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "档案已变化，请刷新",
                            "Profile changed; please refresh",
                        )
                        .into(),
                    ));
                }
                match edit {
                    ProfileEdit::Save(mut p) => {
                        p.validate_for(locale)?;
                        if state.active_profile_id.as_ref() == Some(&p.id) {
                            state.active_profile_id = None
                        }
                        if let Some(existing) = state.named.iter_mut().find(|v| v.id == p.id) {
                            *existing = *p
                        } else {
                            if state.named.len() >= 64 {
                                return Err(CoreError::Conflict(
                                    crate::i18n::pick(
                                        locale,
                                        "设备档案最多保存 64 项",
                                        "At most 64 device profiles can be saved",
                                    )
                                    .into(),
                                ));
                            }
                            state.named.push(*p)
                        }
                    }
                    ProfileEdit::Remove(id) => {
                        state.named.retain(|v| v.id != id);
                        if state.active_profile_id.as_ref() == Some(&id) {
                            state.active_profile_id = None
                        }
                    }
                    _ => unreachable!(),
                }
                Ok(())
            })?;
        }
        drop(lane);
        Ok(self.output_profiles(settings))
    }
}
