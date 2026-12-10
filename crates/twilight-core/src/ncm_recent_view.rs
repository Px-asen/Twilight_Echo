//! Filters on the real local listening projection. Apply them before creating the
//! browse snapshot so search, row positions, playback and shuffle share one order.
use super::*;
#[derive(Clone, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all="camelCase")]
pub struct RecentViewOptions {
    pub text: String,
    pub sort: String,
    pub descending: bool,
    pub lossless: bool,
    pub dsd: bool,
    pub sample_rate: String,
    pub bit_depth: String,
    pub folder: String,
    pub provider: String,
}
impl RecentViewOptions {
    pub fn history_defaults() -> Self {
        Self {
            sort: "lastPlayed".into(),
            descending: true,
            ..Self::default()
        }
    }
    pub fn filter_count(&self) -> usize {
        [
            self.lossless,
            self.dsd,
            !self.sample_rate.is_empty(),
            !self.bit_depth.is_empty(),
            !self.folder.is_empty(),
            !self.provider.is_empty(),
        ]
        .into_iter()
        .filter(|v| *v)
        .count()
    }
    pub fn refine(&self, mut rows: Vec<Value>, source: &str) -> Vec<Value> {
        fn number(v: &Value, k: &str) -> i64 {
            v[k].as_i64()
                .or_else(|| v[k].as_f64().map(|n| n as i64))
                .or_else(|| v[k].as_str()?.parse().ok())
                .unwrap_or(0)
        }
        fn fmt(v: &Value) -> String {
            v["codec"]
                .as_str()
                .or_else(|| v["format"].as_str())
                .filter(|v| !v.is_empty())
                .or_else(|| v["filePath"].as_str()?.rsplit('.').next())
                .unwrap_or_default()
                .to_lowercase()
        }
        let needle = self.text.trim().to_lowercase();
        let folder = self
            .folder
            .trim()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase();
        rows.retain(|v| {
            let codec = fmt(v);
            let dsd = matches!(codec.as_str(), "dsf" | "dff" | "dsd" | "sacd" | "dsdiff")
                || v["isDsd"] == true
                || v["sacdSource"].is_string();
            let lossless =
                dsd || matches!(
                    codec.as_str(),
                    "flac" | "alac" | "wav" | "wave" | "aif" | "aiff" | "ape" | "wv" | "tta"
                ) || v["isLossless"] == true;
            let path = v["filePath"]
                .as_str()
                .unwrap_or("")
                .replace('/', "\\")
                .to_lowercase();
            (!self.lossless || lossless)
                && (!self.dsd || dsd)
                && (self.sample_rate.trim().is_empty()
                    || self.sample_rate.trim().parse::<i64>().ok() == Some(number(v, "sampleRate")))
                && (self.bit_depth.trim().is_empty()
                    || self.bit_depth.trim().parse::<i64>().ok()
                        == Some(number(v, "bitDepth").max(number(v, "bitsPerSample"))))
                && (folder.is_empty()
                    || path.rsplit_once('\\').is_some_and(|(p, _)| {
                        p == folder || p.strip_prefix(&folder).is_some_and(|p| p.starts_with('\\'))
                    }))
                && (source != "all"
                    || self.provider.trim().is_empty()
                    || v["source"].as_str().unwrap_or("local") == self.provider.trim())
                && (needle.is_empty()
                    || ["title", "artist", "album", "filePath", "fileName"]
                        .iter()
                        .any(|k| {
                            v[k].as_str()
                                .is_some_and(|s| s.to_lowercase().contains(&needle))
                        }))
        });
        let key = self.sort.as_str();
        // Descending sorts preserve the original membership order for tied values.
        if self.descending && !key.is_empty() && key != "playlist" {
            rows.reverse()
        }
        match key {
            "title" | "artist" | "album" => rows.sort_by_cached_key(|v| {
                twilight_db::pinyin::build_zh_sort_key(v[key].as_str().unwrap_or(""))
            }),
            "trackNumber" | "sampleRate" | "addedAt" | "lastPlayed" => {
                rows.sort_by_key(|v| number(v, key))
            }
            "duration" => rows.sort_by(|a, b| {
                a[key]
                    .as_f64()
                    .unwrap_or(0.)
                    .total_cmp(&b[key].as_f64().unwrap_or(0.))
            }),
            "format" => rows.sort_by_cached_key(fmt),
            _ => (),
        }
        if self.descending {
            rows.reverse()
        }
        rows
    }
}
