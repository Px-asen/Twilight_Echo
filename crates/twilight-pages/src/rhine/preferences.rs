use serde::{Deserialize, Serialize};
use twilight_gpu_fx::rhine::{ArchiveScene, ArchiveTone, ArrayMode, RenderQuality};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortMode {
    #[default]
    Genre,
    Artist,
    Album,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RhinePreferences {
    pub theme: ArchiveTone,
    pub sort_mode: SortMode,
    pub array_mode: ArrayMode,
    pub remember_column_position: bool,
    pub artist_grid_all_ratios: bool,
    pub use_default_covers: bool,
    pub reduced: bool,
    pub motion_speed: f32,
    pub render_quality: RenderQuality,
    pub bgm: bool,
    pub bgm_volume: f32,
    pub sound: bool,
    pub sound_volume: f32,
    pub volume: f32,
    pub song_transition: String,
    pub show_song_transition_control: bool,
    pub developer_mode: bool,
    pub motion_debug: bool,
    pub lighting: twilight_gpu_fx::rhine::Lighting,
    pub quality: String,
    /// GPUI restoration fields extend the original preference object; unknown
    /// original fields remain owned and merged by the host preference store.
    pub selected_album: Option<String>,
    pub column_positions: std::collections::HashMap<String, String>,
    pub overview: bool,
}
impl Default for RhinePreferences {
    fn default() -> Self {
        Self {
            theme: ArchiveTone::Day,
            sort_mode: SortMode::Genre,
            array_mode: ArrayMode::Filled,
            remember_column_position: true,
            artist_grid_all_ratios: false,
            use_default_covers: false,
            reduced: false,
            motion_speed: 1.,
            render_quality: RenderQuality::default(),
            bgm: true,
            bgm_volume: 0.18,
            sound: true,
            sound_volume: 0.22,
            volume: 0.65,
            song_transition: "fade-in-out".into(),
            show_song_transition_control: true,
            developer_mode: false,
            motion_debug: false,
            lighting: Default::default(),
            quality: "original".into(),
            selected_album: None,
            column_positions: std::collections::HashMap::new(),
            overview: false,
        }
    }
}
impl RhinePreferences {
    pub fn from_experience(value: &serde_json::Value) -> Self {
        let local = &value["localPreferences"]["rhine-music-preferences"];
        let decoded = local
            .as_str()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
        let raw = decoded
            .as_ref()
            .unwrap_or_else(|| if local.is_object() { local } else { value });
        let mut clean = raw.as_object().cloned().unwrap_or_default();
        if !matches!(
            clean.get("theme").and_then(|v| v.as_str()),
            Some("day" | "night")
        ) {
            clean.insert("theme".into(), serde_json::json!("day"));
        }
        if !matches!(
            clean.get("sortMode").and_then(|v| v.as_str()),
            Some("genre" | "artist" | "album")
        ) {
            clean.insert("sortMode".into(), serde_json::json!("genre"));
        }
        if !matches!(
            clean.get("arrayMode").and_then(|v| v.as_str()),
            Some("filled" | "realistic")
        ) {
            clean.insert("arrayMode".into(), serde_json::json!("filled"));
        }
        if !clean.contains_key("songTransition") {
            let mode = if clean.get("songFade") == Some(&serde_json::Value::Bool(false)) {
                "gapless"
            } else {
                "fade-in-out"
            };
            clean.insert("songTransition".into(), serde_json::json!(mode));
        }
        if !clean.contains_key("renderQuality")
            || clean.get("renderQuality").is_some_and(|v| !v.is_object())
        {
            let preset = clean
                .get("quality")
                .and_then(|v| v.as_str())
                .unwrap_or("original");
            let mut q = RenderQuality::default();
            match preset {
                "performance" => {
                    q.scale = 80.;
                    q.pixel_ratio = 1.;
                    q.shadow_size = 1024;
                    q.ao_samples = 0;
                    q.ao_resolution = 0.5;
                    q.depth_of_field = 0.;
                    q.transmission = 0.5;
                    q.anisotropy = 4;
                }
                "high" | "ultra" => {
                    q.scale = if preset == "ultra" { 150. } else { 125. };
                    q.pixel_ratio = 2.;
                    q.antialias = "smaa".into();
                    q.shadow_size = 4096;
                    q.ao_samples = if preset == "ultra" { 64 } else { 32 };
                }
                _ => {}
            }
            clean.insert("renderQuality".into(), serde_json::to_value(q).unwrap());
        }
        let defaults = serde_json::to_value(Self::default()).unwrap();
        for (key, fallback) in defaults.as_object().unwrap() {
            if let Some(value) = clean.get_mut(key) {
                if key == "renderQuality" || key == "lighting" {
                    if let Some(object) = value.as_object_mut() {
                        for (field, default) in fallback.as_object().unwrap() {
                            if let Some(candidate) = object.get(field) {
                                let valid = if matches!(
                                    field.as_str(),
                                    "anisotropy" | "aoSamples" | "shadows"
                                ) {
                                    candidate.as_u64().is_some()
                                } else {
                                    same_type(default, candidate)
                                };
                                if !valid {
                                    object.insert(field.clone(), default.clone());
                                }
                            }
                        }
                    } else {
                        *value = fallback.clone();
                    }
                } else if key == "columnPositions" {
                    if let Some(object) = value.as_object_mut() {
                        object.retain(|_, v| v.is_string());
                    } else {
                        *value = fallback.clone();
                    }
                } else if key == "selectedAlbum" {
                    if !value.is_null() && !value.is_string() {
                        *value = serde_json::Value::Null;
                    }
                } else if !same_type(fallback, value) {
                    *value = fallback.clone();
                }
            }
        }
        let mut result: Self =
            serde_json::from_value(serde_json::Value::Object(clean)).unwrap_or_default();
        result.normalize();
        result
    }
    /// Merge into the original preference object without discarding unknown
    /// lighting/output/legacy fields, then keep its original string encoding.
    pub fn merge_experience(&self, previous: &serde_json::Value) -> serde_json::Value {
        let mut root = previous.as_object().cloned().unwrap_or_default();
        let mut local = root
            .get("localPreferences")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let mut original = local
            .get("rhine-music-preferences")
            .and_then(|v| {
                if v.is_object() {
                    Some(v.clone())
                } else {
                    v.as_str()
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                }
            })
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        if let Some(known) = serde_json::to_value(self)
            .ok()
            .and_then(|v| v.as_object().cloned())
        {
            original.extend(known);
        }
        local.insert(
            "rhine-music-preferences".into(),
            serde_json::Value::String(serde_json::Value::Object(original).to_string()),
        );
        root.insert("localPreferences".into(), serde_json::Value::Object(local));
        serde_json::Value::Object(root)
    }
    pub fn normalize(&mut self) {
        self.lighting.normalize();
        self.motion_speed = self.motion_speed.clamp(0.25, 3.);
        self.bgm_volume = self.bgm_volume.clamp(0., 1.);
        self.sound_volume = self.sound_volume.clamp(0., 1.);
        self.volume = self.volume.clamp(0., 1.);
        self.render_quality.scale = self.render_quality.scale.clamp(50., 200.);
        self.render_quality.pixel_ratio = self.render_quality.pixel_ratio.clamp(1., 3.);
        self.render_quality.anisotropy = self.render_quality.anisotropy.clamp(1, 16);
        self.render_quality.ao_samples = self.render_quality.ao_samples.min(64);
        self.render_quality.shadow_size = self.render_quality.shadow_size.min(4096);
        self.render_quality.transmission = self.render_quality.transmission.clamp(0.25, 1.);
        self.render_quality.ao_resolution = self.render_quality.ao_resolution.clamp(0.5, 1.);
        self.render_quality.depth_of_field = self.render_quality.depth_of_field.clamp(0., 150.);
        self.render_quality.scale = (self.render_quality.scale / 5.).round() * 5.;
        self.render_quality.depth_of_field = (self.render_quality.depth_of_field / 5.).round() * 5.;
        if ![1., 1.5, 2., 3.].contains(&self.render_quality.pixel_ratio) {
            self.render_quality.pixel_ratio = 1.5;
        }
        if ![1, 2, 4, 8, 16].contains(&self.render_quality.anisotropy) {
            self.render_quality.anisotropy = 16;
        }
        if ![0, 16, 32, 64].contains(&self.render_quality.ao_samples) {
            self.render_quality.ao_samples = 32;
        }
        if ![0, 1024, 2048, 4096].contains(&self.render_quality.shadow_size) {
            self.render_quality.shadow_size = 2048;
        }
        if ![0.25, 0.5, 0.75, 1.].contains(&self.render_quality.transmission) {
            self.render_quality.transmission = 1.;
        }
        if ![0.5, 0.75, 1.].contains(&self.render_quality.ao_resolution) {
            self.render_quality.ao_resolution = 1.;
        }
        if !matches!(self.render_quality.antialias.as_str(), "off" | "smaa") {
            self.render_quality.antialias = "off".into();
        }
        if !matches!(self.song_transition.as_str(), "gapless" | "fade-in-out") {
            self.song_transition = "fade-in-out".into();
        }
        if !matches!(
            self.quality.as_str(),
            "performance" | "original" | "high" | "ultra" | "custom"
        ) {
            self.quality = "original".into();
        }
    }
    pub fn apply(&self, scene: &mut ArchiveScene) {
        scene.tone = self.theme;
        scene.array = self.array_mode;
        scene.reduced_motion = self.reduced;
        scene.motion_speed = self.motion_speed;
        scene.lighting = self.lighting.clone();
        scene.quality = self.render_quality.clone();
    }
}
fn same_type(default: &serde_json::Value, value: &serde_json::Value) -> bool {
    match default {
        serde_json::Value::Bool(_) => value.is_boolean(),
        serde_json::Value::String(_) => value.is_string(),
        serde_json::Value::Number(_) => value.is_number(),
        serde_json::Value::Object(_) => value.is_object(),
        serde_json::Value::Array(_) => value.is_array(),
        serde_json::Value::Null => value.is_null(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn original_preferences_keep_quality_units_and_unowned_fields() {
        let old = json!({"localPreferences":{"unrelated":"keep","rhine-music-preferences":json!({"theme":"night","quality":"performance","songFade":false,"audioBackend":"twilight","lighting":{"row":{"mode":"baseline"}},"useDefaultCovers":true}).to_string()},"revision":7});
        let mut prefs = RhinePreferences::from_experience(&old);
        assert_eq!(prefs.theme, ArchiveTone::Night);
        assert_eq!(prefs.song_transition, "gapless");
        assert_eq!(prefs.render_quality.scale, 80.);
        assert_eq!(prefs.render_quality.transmission, 0.5);
        assert_eq!(prefs.render_quality.depth_of_field, 0.);
        prefs.sound = false;
        let merged = prefs.merge_experience(&old);
        let stored: serde_json::Value = serde_json::from_str(
            merged["localPreferences"]["rhine-music-preferences"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(stored["audioBackend"], "twilight");
        assert_eq!(stored["lighting"]["row"]["mode"], "baseline");
        assert_eq!(merged["revision"], 7);
        assert_eq!(merged["localPreferences"]["unrelated"], "keep");
        assert_eq!(stored["sound"], false);
    }
    #[test]
    fn one_invalid_preference_does_not_discard_valid_saved_choices() {
        let old = json!({"theme":"night","sound":false,"bgmVolume":"invalid","renderQuality":{"scale":124,"aoSamples":16.5,"anisotropy":8},"columnPositions":{"keep":"album-a","invalid":42}});
        let prefs = RhinePreferences::from_experience(&old);
        assert_eq!(prefs.theme, ArchiveTone::Night);
        assert!(!prefs.sound);
        assert_eq!(prefs.bgm_volume, 0.18);
        assert_eq!(prefs.render_quality.scale, 125.);
        assert_eq!(prefs.render_quality.ao_samples, 32);
        assert_eq!(prefs.render_quality.anisotropy, 8);
        assert_eq!(prefs.column_positions.len(), 1);
    }
    #[test]
    fn original_lighting_normalizes_each_field_without_losing_other_preferences() {
        let prefs = RhinePreferences::from_experience(
            &json!({"theme":"night","motionSpeed":1.05,"lighting":{"mode":"area","strength":"invalid","width":2,"dayGain":99}}),
        );
        assert_eq!(prefs.theme, ArchiveTone::Night);
        assert_eq!(prefs.motion_speed, 1.05);
        assert_eq!(prefs.lighting.mode, "area");
        assert_eq!(prefs.lighting.strength, 1.3);
        assert_eq!(prefs.lighting.width, 2.);
        assert_eq!(prefs.lighting.day_gain, 20.);
    }
}
