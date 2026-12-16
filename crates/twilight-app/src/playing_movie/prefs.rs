use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, path::Path};
use twilight_core::twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};
use twilight_gpu_fx::MvDisplayMode;
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    pub enabled: bool,
    pub display_mode: MvDisplayMode,
    pub quality: String,
    pub source: String,
    offsets: VecDeque<(String, f64)>,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            enabled: false,
            display_mode: MvDisplayMode::Ambient,
            quality: "auto".into(),
            source: "bili".into(),
            offsets: Default::default(),
        }
    }
}
const OPTS: JsonFileOptions = JsonFileOptions {
    label: "播放页 MV 设置",
    max_bytes: 512 * 1024,
};
impl Prefs {
    fn valid(&self) -> bool {
        matches!(
            self.display_mode,
            MvDisplayMode::Cinema | MvDisplayMode::Ambient
        ) && matches!(self.source.as_str(), "bili" | "ncm")
            && matches!(self.quality.as_str(), "auto" | "1080p" | "720p" | "480p")
            && self.offsets.len() <= 64
            && self
                .offsets
                .iter()
                .all(|(id, s)| !id.is_empty() && (-15. ..=15.).contains(s))
    }
    pub fn load(p: &Path) -> anyhow::Result<Self> {
        Ok(match load_json_file_with_backup(p, OPTS, Self::valid)? {
            JsonFileLoadResult::Missing => Self::default(),
            JsonFileLoadResult::Loaded(v) | JsonFileLoadResult::Recovered { value: v, .. } => v,
        })
    }
    pub fn save(&self, p: &Path) -> anyhow::Result<()> {
        Ok(write_json_value_atomic(p, self, OPTS, Self::valid)?)
    }
    pub fn offset(&self, id: &str) -> f64 {
        self.offsets
            .iter()
            .find(|(k, _)| k == id)
            .map_or(0., |(_, v)| *v)
    }
    pub fn set_offset(&mut self, id: &str, seconds: f64) {
        let value = (seconds * 10.).round().clamp(-150., 150.) / 10.;
        self.offsets.retain(|(k, _)| k != id);
        if value != 0. && !id.is_empty() {
            while self.offsets.len() >= 64 {
                self.offsets.pop_front();
            }
            self.offsets.push_back((id.into(), value));
        }
    }
    pub fn cycle_quality(&mut self) {
        self.quality = match self.quality.as_str() {
            "auto" => "1080p",
            "1080p" => "720p",
            "720p" => "480p",
            _ => "auto",
        }
        .into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_movie_requires_an_explicit_opt_in() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("movie.json");
        let mut prefs = Prefs::load(&file).unwrap();
        assert!(!prefs.enabled);
        let partial: Prefs = serde_json::from_str(r#"{"quality":"720p"}"#).unwrap();
        assert!(!partial.enabled);
        prefs.enabled = true;
        prefs.save(&file).unwrap();
        assert!(Prefs::load(&file).unwrap().enabled);
    }

    #[test]
    fn offsets_follow_the_recording_and_persist_only_the_latest_64() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("movie.json");
        let mut p = Prefs::load(&file).unwrap();
        assert_eq!(p.display_mode, MvDisplayMode::Ambient);
        for i in 0..64 {
            p.set_offset(&i.to_string(), 0.5)
        }
        p.set_offset("0", 3.24);
        p.set_offset("64", 23.);
        assert_eq!(p.offset("1"), 0.);
        assert_eq!(p.offset("64"), 15.);
        p.set_offset("2", 0.);
        p.save(&file).unwrap();
        let loaded = Prefs::load(&file).unwrap();
        assert_eq!(loaded.offset("0"), 3.2);
        assert_eq!(loaded.offset("2"), 0.);
        assert_eq!(loaded.offsets.len(), 63);
    }
}
