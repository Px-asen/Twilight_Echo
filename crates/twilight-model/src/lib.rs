//! Desktop values shared without linking the plugin and library runtimes.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Shipped application locales (`zh-CN` is the baseline / source of truth).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AppLocale {
    /// Simplified Chinese (`zh-CN`, baseline fallback).
    #[default]
    #[serde(rename = "zh-CN")]
    ZhCn,
    /// US English (`en-US`).
    #[serde(rename = "en-US")]
    EnUs,
}

impl AppLocale {
    /// Canonical BCP-47 locale tag (`"zh-CN"` or `"en-US"`).
    pub const fn tag(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// All supported locales.
    pub const ALL: [Self; 2] = [Self::ZhCn, Self::EnUs];

    /// Encodes this locale into a compact integer for lock-free atomic storage.
    #[inline]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::ZhCn => 0,
            Self::EnUs => 1,
        }
    }

    /// Decodes a locale from [`Self::to_u8`], defaulting to [`Self::ZhCn`].
    #[inline]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::EnUs,
            _ => Self::ZhCn,
        }
    }
}

impl fmt::Display for AppLocale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.tag())
    }
}

/// Motion / spring animation policy (`system | full | reduced | off`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MotionPreference {
    /// Follow host OS reduced-motion accessibility preference.
    #[default]
    System,
    /// Enable all spring transitions and parallax shaders.
    Full,
    /// Subtle fades only.
    Reduced,
    /// Disable animated transitions completely.
    Off,
}

impl MotionPreference {
    /// Resolves [`MotionPreference`] given whether the host OS prefers reduced motion.
    pub const fn resolve(self, os_prefers_reduced: bool) -> Self {
        match self {
            Self::System => {
                if os_prefers_reduced {
                    Self::Reduced
                } else {
                    Self::Full
                }
            }
            other => other,
        }
    }
}

/// Default playback order mode stored in settings (`sequential | listLoop | repeat | shuffle | heart`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackOrderMode {
    /// Linear playback stopping at end of queue.
    #[default]
    Sequential,
    /// Wrap continuously at queue boundaries.
    ListLoop,
    /// Repeat active track indefinitely.
    Repeat,
    /// Shuffled queue order.
    Shuffle,
    /// Personalized Heartbeat / AI DJ mode.
    Heart,
}

#[derive(Debug, Clone)]
pub struct CoreRuntimeInfo {
    pub app_version: &'static str,
    pub audio_engine_version: &'static str,
}

#[cfg(feature = "audio-runtime")]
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
    use serde_json::{from_value, json, to_value};

    #[test]
    fn stored_preferences_keep_their_wire_names_and_defaults() {
        assert_eq!(to_value(AppLocale::default()).unwrap(), "zh-CN");
        assert_eq!(to_value(MotionPreference::default()).unwrap(), "system");
        assert_eq!(
            to_value(PlaybackOrderMode::default()).unwrap(),
            "sequential"
        );
        let locale: AppLocale = from_value(json!("en-US")).unwrap();
        assert_eq!(locale, AppLocale::EnUs);
        assert_eq!(AppLocale::from_u8(locale.to_u8()), locale);
        let order: PlaybackOrderMode = from_value(json!("listLoop")).unwrap();
        assert_eq!(order, PlaybackOrderMode::ListLoop);
        assert_eq!(to_value(order).unwrap(), "listLoop");
    }

    #[test]
    fn explicit_motion_overrides_the_os() {
        use MotionPreference::*;
        assert_eq!(System.resolve(true), Reduced);
        assert_eq!(System.resolve(false), Full);
        for mode in [Full, Reduced, Off] {
            assert_eq!(mode.resolve(true), mode);
            assert_eq!(mode.resolve(false), mode);
        }
    }
}
