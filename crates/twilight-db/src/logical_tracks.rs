//! Recording groups and explicit source preferences shared by native search and playlists.
use crate::{
    DbResult,
    identity::get_logical_track_key,
    playlist_migration::{source_key, track_source},
};
use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences, options::CollatorOptions};
use icu_locale_core::locale;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    cmp::Ordering,
    collections::HashMap,
    sync::{Arc, LazyLock},
};

static TITLE_ORDER: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    Collator::try_new(locale!("zh").into(), CollatorOptions::default())
        .expect("compiled Chinese collation")
});
static ID_ORDER: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    Collator::try_new(CollatorPreferences::default(), CollatorOptions::default())
        .expect("compiled default collation")
});
pub fn title_order(left: &str, right: &str) -> Ordering {
    TITLE_ORDER.compare(left, right)
}
pub fn id_order(left: &str, right: &str) -> Ordering {
    ID_ORDER.compare(left, right)
}
fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingVersion {
    pub id: String,
    pub sources: Vec<String>,
    pub preferred_source: Option<String>,
}
/// A version may own all 40,000 allowed source keys. Keep one membership list,
/// shared by every source lookup and by clones of a search-page snapshot.
#[derive(Debug, Default)]
struct SourceIndex {
    versions: Vec<RecordingVersion>,
    by_source: HashMap<String, usize>,
}
#[derive(Debug, Clone, Default)]
pub struct Versions(Arc<SourceIndex>);
impl Versions {
    pub fn new(versions: Vec<RecordingVersion>) -> Self {
        let by_source = versions
            .iter()
            .enumerate()
            .flat_map(|(i, v)| v.sources.iter().cloned().map(move |s| (s, i)))
            .collect();
        Self(Arc::new(SourceIndex {
            versions,
            by_source,
        }))
    }
    pub fn version(&self, track: &Value) -> DbResult<Option<&RecordingVersion>> {
        Ok(self
            .0
            .by_source
            .get(&source_key(track)?)
            .map(|&i| &self.0.versions[i]))
    }
    pub fn preferred(&self, track: &Value) -> DbResult<bool> {
        let key = source_key(track)?;
        Ok(self
            .0
            .by_source
            .get(&key)
            .is_some_and(|&i| self.0.versions[i].preferred_source.as_ref() == Some(&key)))
    }
    pub fn preferred_keys(&self) -> impl Iterator<Item = &str> {
        self.0
            .versions
            .iter()
            .filter_map(|v| v.preferred_source.as_deref())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    pub track: Value,
    pub source: String,
    pub source_name: String,
    pub local: bool,
    pub lossless: bool,
    pub provider_available: bool,
    pub provider_reliability: f64,
}
impl Variant {
    pub fn new(
        mut track: Value,
        source: Option<&str>,
        name: Option<&str>,
        available: bool,
        reliability: f64,
    ) -> DbResult<Self> {
        source_key(&track)?;
        let id = text(&track, "id");
        let actual = if text(&track, "source").is_empty() {
            source
                .map(|s| s.trim().to_lowercase())
                .unwrap_or_else(|| track_source(id, &track))
        } else {
            track_source(id, &track)
        };
        let local = actual == "local";
        let format = text(&track, "format").trim().to_lowercase();
        let lossless = matches!(
            format.as_str(),
            "flac"
                | "alac"
                | "wav"
                | "wave"
                | "aiff"
                | "aif"
                | "ape"
                | "wv"
                | "dsf"
                | "dff"
                | "mqa"
        ) || track["bitDepth"].as_f64().is_some_and(|v| v >= 16.);
        track["source"] = actual.clone().into();
        source_key(&track)?;
        Ok(Self {
            track,
            source_name: name
                .unwrap_or(if local { "本地音乐" } else { &actual })
                .into(),
            source: actual,
            local,
            lossless,
            provider_available: available,
            provider_reliability: if local {
                1.
            } else if reliability.is_finite() {
                reliability.clamp(0., 1.)
            } else {
                0.
            },
        })
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogicalTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub preferred_track: Value,
    pub variants: Vec<Variant>,
    pub preference_unavailable: bool,
}

pub fn recording_hint(track: &Value) -> String {
    let combined = format!("{} {}", text(track, "title"), text(track, "album")).to_lowercase();
    let mut found = Vec::new();
    let mut at = 0;
    while at < combined.len() {
        let mut matched = None;
        for token in [
            "live",
            "现场",
            "remastered",
            "remaster",
            "重制",
            "acoustic",
            "unplugged",
            "不插电",
            "instrumental",
            "伴奏",
        ] {
            if !combined[at..].starts_with(token) {
                continue;
            }
            let word = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
            if token.is_ascii()
                && (combined[..at].chars().next_back().is_some_and(word)
                    || combined[at + token.len()..]
                        .chars()
                        .next()
                        .is_some_and(word))
            {
                continue;
            }
            matched = Some(token);
            break;
        }
        if let Some(token) = matched {
            found.push(token);
            at += token.len();
        } else {
            at += combined[at..].chars().next().unwrap().len_utf8();
        }
    }
    found.sort();
    found.join(":")
}
fn remote_ref(track: &Value) -> Option<(String, String)> {
    let id = text(track, "id");
    let source = track_source(id, track);
    if source == "local" {
        return None;
    }
    if let Some(value) = track.get("ncmSongId").filter(|v| !v.is_null()) {
        return Some((
            "ncm".into(),
            value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string()),
        ));
    }
    id.split_once(':')
        .filter(|(prefix, id)| !prefix.is_empty() && !id.trim().is_empty())
        .map(|(_, id)| (source, id.trim().into()))
}
pub fn can_share(left: &Value, right: &Value, versions: &Versions) -> DbResult<bool> {
    if source_key(left)? == source_key(right)? {
        return Ok(true);
    }
    let lv = versions.version(left)?;
    let rv = versions.version(right)?;
    if lv.is_some() || rv.is_some() {
        return Ok(lv.is_some_and(|l| rv.is_some_and(|r| l.id == r.id)));
    }
    let key = |t: &Value| get_logical_track_key(text(t, "id"), text(t, "title"), text(t, "artist"));
    if key(left) != key(right) || recording_hint(left) != recording_hint(right) {
        return Ok(false);
    }
    if let (Some((lp, li)), Some((rp, ri))) = (remote_ref(left), remote_ref(right))
        && lp == rp
        && li != ri
    {
        return Ok(false);
    }
    let l = left["duration"].as_f64().unwrap_or(0.);
    let r = right["duration"].as_f64().unwrap_or(0.);
    Ok(l == 0. || r == 0. || (l - r).abs() <= 8.)
}
pub fn priority(left: &Variant, right: &Variant, versions: &Versions) -> DbResult<Ordering> {
    Ok(versions
        .preferred(&right.track)?
        .cmp(&versions.preferred(&left.track)?)
        .then(right.local.cmp(&left.local))
        .then(right.lossless.cmp(&left.lossless))
        .then(right.provider_available.cmp(&left.provider_available))
        .then(
            right
                .provider_reliability
                .total_cmp(&left.provider_reliability),
        ))
}
pub fn build(inputs: Vec<Variant>, versions: &Versions) -> DbResult<Vec<LogicalTrack>> {
    let mut groups: Vec<LogicalTrack> = Vec::new();
    let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
    for variant in inputs {
        let key = versions
            .version(&variant.track)?
            .map(|v| format!("version:{}", v.id))
            .unwrap_or_else(|| {
                get_logical_track_key(
                    text(&variant.track, "id"),
                    text(&variant.track, "title"),
                    text(&variant.track, "artist"),
                )
            });
        let mut existing = None;
        if let Some(candidates) = by_key.get(&key) {
            for index in candidates {
                let mut compatible = true;
                if !key.starts_with("version:") {
                    for member in &groups[*index].variants {
                        if !can_share(&member.track, &variant.track, versions)? {
                            compatible = false;
                            break;
                        }
                    }
                }
                if compatible {
                    existing = Some(*index);
                    break;
                }
            }
        }
        if let Some(index) = existing {
            groups[index].variants.push(variant);
            continue;
        }
        let fallback = |key, default| {
            let value = text(&variant.track, key).trim();
            if value.is_empty() { default } else { value }.to_owned()
        };
        let id = if by_key.get(&key).is_some_and(|g| !g.is_empty()) {
            format!("{key}:{}", source_key(&variant.track)?)
        } else {
            key.clone()
        };
        by_key.entry(key).or_default().push(groups.len());
        groups.push(LogicalTrack {
            id,
            title: fallback("title", "未知歌曲"),
            artist: fallback("artist", "未知艺术家"),
            album: fallback("album", "未知专辑"),
            preferred_track: variant.track.clone(),
            variants: vec![variant],
            preference_unavailable: false,
        });
    }
    for group in &mut groups {
        // Source identities were validated during construction; comparisons cannot fail.
        group.variants.sort_by(|a, b| {
            priority(a, b, versions)
                .expect("validated source identity")
                .then_with(|| title_order(text(&a.track, "title"), text(&b.track, "title")))
                .then_with(|| id_order(text(&a.track, "id"), text(&b.track, "id")))
        });
        group.preferred_track = group.variants[0].track.clone();
        if let Some(preferred) = versions
            .version(&group.preferred_track)?
            .and_then(|v| v.preferred_source.as_ref())
            .filter(|s| !s.is_empty())
        {
            group.preference_unavailable = !group.variants.iter().any(|v| {
                v.provider_available && source_key(&v.track).as_ref().ok() == Some(preferred)
            });
        }
    }
    Ok(groups)
}
