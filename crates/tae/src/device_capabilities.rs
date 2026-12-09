//! DoP and native DSD advertisements, not the negotiated playback format.
//! Precedence follows src/shared/audioDeviceCapabilities.ts.
use crate::types::AudioDeviceOption;
fn explicit(s: Option<&str>) -> Option<&'static str> {
    ["verified", "runtime-probed", "unknown", "unsupported"]
        .into_iter()
        .find(|v| Some(*v) == s)
}
impl AudioDeviceOption {
    pub fn capability_states(&self) -> (&'static str, &'static str) {
        let id = self.id.to_ascii_lowercase();
        let backend = self.backend.to_ascii_lowercase();
        let backend = if backend.is_empty() {
            if id.starts_with("asio:") {
                "asio"
            } else if id.starts_with("wasapi:") {
                "wasapi"
            } else if id.starts_with("coreaudio:") {
                "coreaudio"
            } else if ["alsa:", "hw:", "plughw:"]
                .iter()
                .any(|p| id.starts_with(p))
            {
                "alsa"
            } else {
                ""
            }
        } else {
            &backend
        };
        let path = self.path_kind.to_ascii_lowercase();
        let path = if path.is_empty() {
            if id == "auto" || id == "default" {
                "default"
            } else if id.starts_with("hw:") || id.starts_with("alsa:hw:") {
                "hw"
            } else if id.starts_with("plughw:") || id.starts_with("alsa:plughw:") {
                "plughw"
            } else if id.starts_with("wasapi:") {
                "endpoint"
            } else if id.starts_with("coreaudio:") {
                "hal"
            } else if id.starts_with("asio:") {
                "asio"
            } else {
                ""
            }
        } else {
            &path
        };
        let endpoint =
            matches!(backend, "wasapi" | "coreaudio") || matches!(path, "endpoint" | "hal");
        let dop = explicit(self.dop_support_state.as_deref()).unwrap_or_else(|| {
            if self.supports_dop == Some(true)
                || !self.dop_carrier_sample_rates.is_empty()
                || !self.dop_carrier_formats.is_empty()
            {
                "verified"
            } else if self.supports_dop == Some(false) {
                "unsupported"
            } else if endpoint || self.is_default || path == "default" {
                "runtime-probed"
            } else {
                "unknown"
            }
        });
        let native = explicit(self.native_dsd_support_state.as_deref()).unwrap_or_else(|| {
            if self.supports_native_dsd == Some(true)
                || !self.native_dsd_sample_rates.is_empty()
                || !self.native_dsd_sample_formats.is_empty()
                || !self.supported_dsd_rates.is_empty()
            {
                "verified"
            } else if self.supports_native_dsd == Some(false) || endpoint {
                "unsupported"
            } else if backend == "alsa" && path == "hw" {
                "runtime-probed"
            } else if backend == "asio" || path == "asio" {
                "unknown"
            } else if self.is_default || path == "default" {
                "unsupported"
            } else {
                "unknown"
            }
        });
        (dop, native)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_evidence_matches_the_original_device_classifier() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../tests/fixtures/device_capabilities.json"))
                .unwrap();
        for case in cases {
            let device: AudioDeviceOption = serde_json::from_value(case["device"].clone()).unwrap();
            assert_eq!(
                device.capability_states(),
                (
                    case["dop"].as_str().unwrap(),
                    case["native"].as_str().unwrap()
                ),
                "{case}"
            );
            let wire = serde_json::to_value(&device).unwrap();
            for key in ["supportsDop", "supportsNativeDsd"] {
                assert_eq!(
                    wire.get(key),
                    case["device"].get(key),
                    "lost missing-vs-negative information for {case}"
                );
            }
        }
    }
}
