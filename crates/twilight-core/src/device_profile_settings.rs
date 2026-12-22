//! Both historical native stable-device entries and full Electron v1 named
//! profiles share one canonical on-disk array. Preserve the older public entry
//! type; never collapse named presets just because they target the same DAC.
use crate::{CoreError, CoreResult};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};
use tae::{
    router::AudioDeviceProfile,
    types::{AudioProcessingSettings, DsdRouteSettings, OutputBackend, OutputConfig, OutputStageConfig},
};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedProfile {
    pub version: u8,
    pub id: String,
    pub name: String,
    pub stable_device_id: String,
    pub backend: OutputBackend,
    #[serde(default)]
    pub exclusive_mode: bool,
    #[serde(default)]
    pub output_config: OutputConfig,
    #[serde(default = "default_ceiling")]
    pub volume_ceiling: f64,
    #[serde(default)]
    pub output_stage: OutputStageConfig,
    #[serde(default)]
    pub processing: ProfileProcessing,
    #[serde(default)]
    pub dsp_scene_id: Option<String>,
    #[serde(default)]
    pub auto_apply: bool,
}
fn default_ceiling() -> f64 {
    0.7
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ProfileProcessing {
    pub dsp_enabled: bool,
    pub direct_mode: bool,
    pub eq_enabled: bool,
    pub convolver_enabled: bool,
    pub crossfeed_enabled: bool,
    pub crossfeed_strength: f64,
    pub volume_normalization: tae::types::ReplayGainMode,
    pub dsd_output_mode: tae::types::DsdMode,
    #[serde(default = "rate")]
    pub dsd_rate_policy: String,
    #[serde(default = "program")]
    pub sacd_program_mode: String,
    pub dsd_route: Value,
}
fn rate() -> String {
    "pcm-fallback".into()
}
fn program() -> String {
    "auto".into()
}
impl ProfileProcessing {
    pub fn from_current(proc: &AudioProcessingSettings, _cfg: &OutputConfig) -> Self {
        Self {
            dsp_enabled: proc.dsp_enabled && !proc.direct_mode,
            direct_mode: proc.direct_mode,
            eq_enabled: proc.eq_enabled,
            convolver_enabled: proc.convolver_enabled,
            crossfeed_enabled: proc.crossfeed_enabled,
            crossfeed_strength: proc.crossfeed_strength,
            volume_normalization: proc.volume_normalization,
            dsd_output_mode: proc.dsd_output_mode,
            dsd_rate_policy: proc.dsd_rate_policy.clone(),
            sacd_program_mode: proc.sacd_program_mode.clone(),
            // The DSP route is authoritative. OutputConfig only carries the legacy
            // three-field projection and cannot represent either policy switch.
            dsd_route: json!(proc.dsd_route),
        }
    }

    /// Matches the source's normalizeDsdRouteSettings, including absent fields
    /// in earlier saved profiles. Keep the public JSON shape for existing callers.
    pub(crate) fn route(&self) -> DsdRouteSettings {
        let route = &self.dsd_route;
        DsdRouteSettings {
            enabled: route["enabled"] == true,
            backend: route["backend"].as_str().unwrap_or_default().trim().into(),
            device: route["device"].as_str().unwrap_or_default().trim().into(),
            apply_to_pcm_to_dsd: route["applyToPcmToDsd"] != false,
            strict_passthrough: route["strictPassthrough"] == true,
        }
    }

    pub fn merge(&self, proc: &mut AudioProcessingSettings, cfg: &mut OutputConfig) {
        proc.dsp_enabled = self.dsp_enabled && !self.direct_mode;
        proc.direct_mode = self.direct_mode;
        proc.eq_enabled = self.eq_enabled;
        proc.convolver_enabled = self.convolver_enabled;
        proc.crossfeed_enabled = self.crossfeed_enabled;
        proc.crossfeed_strength = self.crossfeed_strength.clamp(0., 1.);
        proc.volume_normalization = self.volume_normalization;
        proc.dsd_output_mode = self.dsd_output_mode;
        proc.dsd_rate_policy = self.dsd_rate_policy.clone();
        proc.sacd_program_mode = self.sacd_program_mode.clone();
        let route = self.route();
        cfg.dsd_route_enabled = route.enabled;
        cfg.dsd_route_backend = route.backend.clone();
        cfg.dsd_route_device_id = route.device.clone();
        proc.dsd_route = route;
    }
}
impl NamedProfile {
    pub fn validate(&mut self) -> CoreResult<()> {
        self.validate_for(crate::i18n::AppLocale::ZhCn)
    }
    pub fn validate_for(&mut self, locale: crate::i18n::AppLocale) -> CoreResult<()> {
        self.name = self.name.trim().chars().take(100).collect();
        self.id = self.id.trim().chars().take(128).collect();
        self.stable_device_id = self.stable_device_id.trim().chars().take(1024).collect();
        if self.version != 1 || self.name.is_empty() || self.id.is_empty() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请输入有效的档案名称",
                "Please enter a valid profile name",
            )));
        }
        if self.stable_device_id.is_empty() || tae::is_default_device_alias(&self.stable_device_id)
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请选择明确的绑定设备",
                "Please select a specific bound device",
            )));
        }
        if !matches!(
            self.backend,
            OutputBackend::Wasapi
                | OutputBackend::Asio
                | OutputBackend::Coreaudio
                | OutputBackend::Alsa
        ) {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "不支持的档案后端",
                "Unsupported profile backend",
            )));
        }
        if !self.volume_ceiling.is_finite() || !(0.0..=1.0).contains(&self.volume_ceiling) {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "软件音量上限应为 0 至 100%",
                "Software volume ceiling must be between 0 and 100%",
            )));
        }
        if self.backend == OutputBackend::Alsa {
            self.exclusive_mode = tae::types::alsa_direct(&self.stable_device_id);
        } else if !matches!(self.backend, OutputBackend::Wasapi | OutputBackend::Coreaudio) {
            self.exclusive_mode = false
        }
        self.processing.dsd_route = json!(self.processing.route());
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileSettings {
    pub volume_ceiling: f64,
    pub profiles: Vec<AudioDeviceProfile>,
    pub named: Vec<NamedProfile>,
    pub active_profile_id: Option<String>,
    pub output_stage_override: Option<OutputStageConfig>,
}
impl Default for ProfileSettings {
    fn default() -> Self {
        Self {
            volume_ceiling: 1.,
            profiles: vec![],
            named: vec![],
            active_profile_id: None,
            output_stage_override: None,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Wire {
    version: u8,
    volume_ceiling: f64,
    profiles: Vec<Value>,
    active_profile_id: Option<String>,
    output_stage_override: Option<OutputStageConfig>,
}
impl Default for Wire {
    fn default() -> Self {
        Self {
            version: 1,
            volume_ceiling: 1.,
            profiles: vec![],
            active_profile_id: None,
            output_stage_override: None,
        }
    }
}
impl Serialize for ProfileSettings {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let profiles = self
            .profiles
            .iter()
            .map(serde_json::to_value)
            .chain(self.named.iter().map(serde_json::to_value))
            .collect::<Result<Vec<_>, _>>()
            .map_err(serde::ser::Error::custom)?;
        Wire {
            version: 1,
            volume_ceiling: self.volume_ceiling,
            profiles,
            active_profile_id: self.active_profile_id.clone(),
            output_stage_override: self.output_stage_override.clone(),
        }
        .serialize(s)
    }
}
impl<'de> Deserialize<'de> for ProfileSettings {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let wire = Wire::deserialize(d)?;
        let mut out = Self {
            volume_ceiling: wire.volume_ceiling,
            output_stage_override: wire.output_stage_override,
            ..Default::default()
        };
        for p in wire.profiles {
            if p.get("stableDeviceId").is_some() || p.get("version").is_some() {
                if let Ok(mut v) = serde_json::from_value::<NamedProfile>(p)
                    && wire.version == 1
                    && out.named.len() < 64
                    && v.validate().is_ok()
                    && !out.named.iter().any(|o| o.id == v.id)
                {
                    out.named.push(v)
                }
            } else {
                out.profiles
                    .push(serde_json::from_value(p).map_err(serde::de::Error::custom)?)
            }
        }
        out.active_profile_id = wire
            .active_profile_id
            .filter(|id| out.named.iter().any(|p| p.id == *id));
        Ok(out)
    }
}
