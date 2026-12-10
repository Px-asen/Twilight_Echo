use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use tae::EqBand;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqPreset {
    pub id: String,
    pub name: String,
    pub eq_mode: String,
    pub eq_preamp: f64,
    pub eq_bands: Vec<EqBand>,
}

fn number(v: &Value, lo: f64, hi: f64, fallback: f64) -> f64 {
    v.as_f64()
        .filter(|n| n.is_finite())
        .map_or(fallback, |n| n.clamp(lo, hi))
}
fn string(v: &Value) -> String {
    v.as_str().unwrap_or("").to_owned()
}
pub(crate) fn bands(raw: &Value, parametric: bool) -> Vec<EqBand> {
    let freqs = [
        31., 62., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
    ];
    let count = if parametric {
        raw.as_array().map_or(10, Vec::len).min(32)
    } else {
        10
    };
    (0..count)
        .map(|i| {
            let b = &raw[i];
            let f = b["filterType"].as_str().unwrap_or("");
            EqBand {
                frequency: number(&b["frequency"], 10., 96000., freqs[i % 10]),
                gain: number(
                    &b["gain"],
                    if parametric { -24. } else { -12. },
                    if parametric { 24. } else { 12. },
                    0.,
                ),
                q: number(
                    &b["q"],
                    if parametric { 0.1 } else { 0.25 },
                    if parametric { 20. } else { 8. },
                    1.,
                ),
                enabled: b["enabled"] != false,
                filter_type: match f {
                    "lowShelf" | "highShelf" | "bandPass" | "lowPass" | "highPass" | "allPass"
                    | "notch" => f,
                    _ => "peak",
                }
                .into(),
                channel_mask: Some(
                    number(&b["channelMask"], 0., u32::MAX as f64, u32::MAX as f64) as u32,
                ),
            }
        })
        .collect()
}
pub fn clipped_name(name: &str) -> String {
    let mut used = 0;
    name.trim()
        .chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= 40
        })
        .collect()
}
fn presets(raw: &Value) -> Vec<EqPreset> {
    let mut ids = HashSet::new();
    raw.as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, v)| v.is_object())
        .take(64)
        .map(|(i, p)| {
            let base = p["id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("custom-{i}"));
            let mut id = base.clone();
            let mut suffix = 1;
            while !ids.insert(id.clone()) {
                id = format!("{base}-{suffix}");
                suffix += 1;
            }
            let name = clipped_name(&string(&p["name"]));
            let parametric = p["eqMode"] == "parametric";
            EqPreset {
                id,
                name: if name.is_empty() {
                    format!("Preset {}", i + 1)
                } else {
                    name
                },
                eq_mode: if parametric { "parametric" } else { "graphic" }.into(),
                eq_preamp: number(&p["eqPreamp"], -24., 24., 0.),
                eq_bands: bands(&p["eqBands"], parametric),
            }
        })
        .collect()
}
pub(crate) fn read_custom<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<EqPreset>, D::Error> {
    Ok(presets(&Value::deserialize(d)?))
}
pub(crate) fn read_builtin<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<EqPreset>>, D::Error> {
    let raw = Value::deserialize(d)?;
    Ok(raw.is_array().then(|| presets(&raw)))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoPreamp {
    pub enabled: bool,
    pub manual_db: Option<f64>,
}
pub(crate) fn read_auto<'de, D: Deserializer<'de>>(d: D) -> Result<Option<AutoPreamp>, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(if v.is_object() {
        let enabled = v["enabled"] == true;
        Some(AutoPreamp {
            enabled,
            manual_db: v["manualDb"]
                .as_f64()
                .filter(|n| enabled && (-24.0..=24.0).contains(n)),
        })
    } else {
        None
    })
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HeadphoneCompensation {
    pub enabled: bool,
    pub product_id: String,
    pub product_name: String,
    pub vendor_name: String,
    pub eq_id: String,
    pub author: String,
    pub details: String,
    pub link: String,
    pub preamp_db: f64,
    pub bands: Vec<EqBand>,
}
pub(crate) fn read_headphone<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<HeadphoneCompensation, D::Error> {
    let v = Value::deserialize(d)?;
    let b = &v["bands"];
    Ok(HeadphoneCompensation {
        enabled: v["enabled"] == true,
        product_id: string(&v["productId"]),
        product_name: string(&v["productName"]),
        vendor_name: string(&v["vendorName"]),
        eq_id: string(&v["eqId"]),
        author: string(&v["author"]),
        details: string(&v["details"]),
        link: string(&v["link"]),
        preamp_db: number(&v["preampDb"], -24., 24., 0.),
        bands: if b.is_array() { bands(b, true) } else { vec![] },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::AppSettings;
    use serde_json::json;
    #[test]
    fn original_preset_settings_shape_and_limits() {
        let s:AppSettings=serde_json::from_value(json!({"audioEqBuiltInPresets":[],"audioEqPresets":[null,{"id":"shared","name":" Œ ","eqMode":"parametric","eqPreamp":80,"eqBands":[{"gain":27,"q":0,"frequency":125000,"channelMask":0,"filterType":"highShelf"}]},{"id":"shared","eqBands":[]},{"eqMode":"parametric","eqBands":[]}],"audioEqAutoPreamp":{"enabled":true,"manualDb":-2.5},"headphoneCompensation":{"enabled":true,"productName":"Reference","bands":[{"frequency":800,"gain":2,"channelMask":2}]}})).unwrap();
        assert_eq!(s.audio_eq_built_in_presets, Some(vec![]));
        assert_eq!(s.audio_eq_presets[1].id, "shared-1");
        let p = &s.audio_eq_presets[0];
        assert_eq!((&*p.name, p.eq_preamp), ("Œ", 24.));
        assert_eq!(
            (
                p.eq_bands[0].q,
                p.eq_bands[0].frequency,
                p.eq_bands[0].gain,
                p.eq_bands[0].channel_mask
            ),
            (0.1, 96000., 24., Some(0))
        );
        assert_eq!(s.audio_eq_presets[1].eq_bands.len(), 10);
        assert!(s.audio_eq_presets[2].eq_bands.is_empty());
        assert_eq!(s.audio_eq_auto_preamp.unwrap().manual_db, Some(-2.5));
        assert_eq!(s.headphone_compensation.bands[0].channel_mask, Some(2));
        let absent: AppSettings =
            serde_json::from_value(json!({"audioEqBuiltInPresets":"broken","audioEqPresets":null}))
                .unwrap();
        assert!(absent.audio_eq_built_in_presets.is_none());
        let raw = serde_json::to_value(absent).unwrap();
        assert_eq!(raw["audioEqBuiltInPresets"], Value::Null);
        assert_eq!(raw["audioEqPresets"], json!([]));
        assert!(raw.get("audioEqAutoPreamp").is_some_and(Value::is_null));
    }
}

impl HeadphoneCompensation {
    pub fn contribution(&self) -> Option<tae::dsp::OpraProfile> {
        (self.enabled && !self.bands.is_empty()).then(|| tae::dsp::OpraProfile {
            id: self.eq_id.clone(),
            model: self.product_name.clone(),
            preamp_db: self.preamp_db,
            bands: self.bands.clone(),
        })
    }
}

impl EqPreset {
    pub fn normalize_curve(&mut self) {
        let parametric = self.eq_mode == "parametric";
        self.eq_mode = if parametric { "parametric" } else { "graphic" }.into();
        self.eq_preamp = self.eq_preamp.clamp(-24., 24.);
        self.eq_bands = bands(&serde_json::json!(self.eq_bands), parametric);
    }
}

impl HeadphoneCompensation {
    /// Electron persisted the effective EQ inside scene graphs but the editable EQ in
    /// audioProcessing. Recover that editable node before applying our transient overlay.
    pub fn manual_graph_on_restore(
        &self,
        p: &tae::AudioProcessingSettings,
        mut g: tae::types::DspGraphConfig,
    ) -> tae::types::DspGraphConfig {
        if !self.enabled || self.bands.is_empty() {
            return g;
        }
        let Some(n) = g
            .nodes
            .iter_mut()
            .find(|n| n.node_type == tae::types::DspNodeType::Equalizer)
        else {
            return g;
        };
        let Some(stored) = n
            .params
            .get("bands")
            .and_then(|v| serde_json::from_value::<Vec<tae::EqBand>>(v.clone()).ok())
        else {
            return g;
        };
        let expected: Vec<_> = self.bands.iter().chain(&p.eq_bands).collect();
        let same = |a: &tae::EqBand, b: &tae::EqBand| {
            a.frequency == b.frequency
                && a.gain == b.gain
                && a.q == b.q
                && a.enabled == b.enabled
                && a.filter_type == b.filter_type
                && a.channel_mask.unwrap_or(u32::MAX) == b.channel_mask.unwrap_or(u32::MAX)
        };
        if (stored.len() == expected.len() || stored.len() == expected.len().min(32))
            && stored.iter().zip(expected).all(|(a, b)| same(a, b))
        {
            n.params
                .insert("bands".into(), serde_json::json!(p.eq_bands));
            n.params.insert("mode".into(), p.eq_mode.clone().into());
            n.params.insert("preampDb".into(), p.eq_preamp.into());
        }
        g
    }
}
