//! Source-compatible numeric output parameters. Keep unrelated driver extensions intact.
use tae::OutputConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpmixParameter {
    CenterGain,
    LfeGain,
    LfeLowpassHz,
    SurroundGain,
    SideGain,
    SurroundDelayMs,
}
impl UpmixParameter {
    pub const ALL: [Self; 6] = [
        Self::CenterGain,
        Self::LfeGain,
        Self::LfeLowpassHz,
        Self::SurroundGain,
        Self::SideGain,
        Self::SurroundDelayMs,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::CenterGain => "upmixCenterGain",
            Self::LfeGain => "upmixLfeGain",
            Self::LfeLowpassHz => "upmixLfeLowpassHz",
            Self::SurroundGain => "upmixSurroundGain",
            Self::SideGain => "upmixSideGain",
            Self::SurroundDelayMs => "upmixSurroundDelayMs",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }
    pub fn bounds(self) -> (f64, f64, f64) {
        match self {
            #[allow(clippy::approx_constant)]
            Self::CenterGain => (0., 2., 0.7071),
            Self::LfeGain | Self::SurroundGain => (0., 2., 0.5),
            Self::SideGain => (0., 2., 0.3),
            Self::LfeLowpassHz => (20., 500., 120.),
            Self::SurroundDelayMs => (0., 100., 0.),
        }
    }
    pub fn value(self, config: &OutputConfig) -> f64 {
        let (min, max, default) = self.bounds();
        config
            .device_parameters
            .get(self.key())
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(min, max))
            .unwrap_or(default)
    }
}

/// `src/shared/audioOutputConfig.ts`: numeric bounds and defaults are part of saved settings.
pub(crate) fn normalize_advanced_output(config: &mut OutputConfig) {
    config.preferred_buffer_size = config.preferred_buffer_size.min(32768);
    for parameter in UpmixParameter::ALL {
        config.device_parameters.insert(
            parameter.key().into(),
            serde_json::json!(parameter.value(config)),
        );
    }
    let start = config
        .device_parameters
        .get("asioOutputChannelStart")
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite())
        .unwrap_or(0.)
        .clamp(0., 255.)
        .trunc() as u32;
    config
        .device_parameters
        .insert("asioOutputChannelStart".into(), serde_json::json!(start));
    let push = config
        .device_parameters
        .get("wasapiExclusivePushMode")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    config
        .device_parameters
        .insert("wasapiExclusivePushMode".into(), serde_json::json!(push));
}
