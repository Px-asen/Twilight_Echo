//! Portable wire contract: the five data-only built-ins are emitted by
//! src/shared/lyricsPresets.ts (BUILTIN_LYRICS_PRESETS), not recreated from labels.
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::LazyLock};
use twilight_pages::playing_music::{
    LyricsAppearanceSettings as Appearance, LyricsStyleTarget as Target, LyricsTextStyle,
};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub builtin: bool,
    pub appearance: Appearance,
}
pub static BUILTINS: LazyLock<Vec<Preset>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("builtin-presets.json")).expect("versioned lyric builtins")
});
pub const MAX_CUSTOM: usize = 20;
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profiles {
    pub active_id: String,
    pub custom: Vec<Preset>,
    /// The playing-page "Aa" hint was seen (customizer opened or dismissed).
    pub intro_seen: bool,
}
impl Default for Profiles {
    fn default() -> Self {
        Self {
            active_id: "default".into(),
            custom: vec![],
            intro_seen: false,
        }
    }
}
impl Profiles {
    pub fn read(value: Option<&serde_json::Value>) -> Self {
        let mut s = Self::default();
        let Some(value) = value else { return s };
        s.intro_seen = value["introSeen"].as_bool().unwrap_or(false);
        let mut seen: HashSet<String> = BUILTINS.iter().map(|p| p.id.clone()).collect();
        for item in value["custom"].as_array().into_iter().flatten() {
            let Some(id) = item["id"].as_str().filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            let id: String = id.trim().chars().take(64).collect();
            if !seen.insert(id.clone()) {
                continue;
            }
            let name = item["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(48).collect())
                .unwrap_or_else(|| format!("方案 {}", s.custom.len() + 1));
            s.custom.push(Preset {
                id,
                name,
                builtin: false,
                appearance: Appearance::from_stored(item.get("appearance")),
            });
            if s.custom.len() == MAX_CUSTOM {
                break;
            }
        }
        if let Some(id) = value["activeId"].as_str().filter(|id| seen.contains(*id)) {
            s.active_id = id.into();
        }
        s
    }
    pub fn apply(&mut self, id: &str) -> Option<Appearance> {
        let p = BUILTINS.iter().chain(&self.custom).find(|p| p.id == id)?;
        self.active_id = p.id.clone();
        Some(p.appearance.clone())
    }
    pub fn add(&mut self, id: String, name: &str, a: &Appearance) -> bool {
        let name: String = name.trim().chars().take(48).collect();
        if name.is_empty() || self.custom.len() >= MAX_CUSTOM {
            return false;
        }
        self.active_id = id.clone();
        self.custom.push(Preset {
            id,
            name,
            builtin: false,
            appearance: a.clone(),
        });
        true
    }
    pub fn delete(&mut self, id: &str) -> bool {
        let n = self.custom.len();
        self.custom.retain(|p| p.id != id);
        if n == self.custom.len() {
            return false;
        }
        if self.active_id == id {
            self.active_id = "default".into();
        }
        true
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Number {
    Size,
    Weight,
    Leading,
    Opacity,
    Tracking,
    BgOpacity,
    Highlight,
    Inactive,
    Gap,
    Width,
    Offset,
    Cover,
    Radius,
    TranslationGap,
    Scale,
    Blur,
    Cascade,
}
impl Number {
    pub fn spec(self) -> (&'static str, &'static str, f64, f64, f64, &'static str) {
        use Number::*;
        match self {
            Size => ("size", "字号", 12., 48., 1., "px"),
            Weight => ("weight", "字重", 300., 900., 100., ""),
            Leading => ("leading", "行间距", 1.1, 2.8, 0.05, ""),
            Opacity => ("opacity", "文字透明度", 10., 100., 5., "%"),
            Tracking => ("tracking", "字间距", -0.05, 0.4, 0.01, "em"),
            BgOpacity => ("surface-opacity", "背景透明度", 0., 100., 5., "%"),
            Highlight => ("highlight", "效果强度", 0., 100., 5., "%"),
            Inactive => ("inactive", "非当前行整体可见度", 10., 100., 5., "%"),
            Gap => ("gap", "封面间距", 0., 160., 2., "px"),
            Width => ("width", "歌词最大宽度", 420., 1200., 10., "px"),
            Offset => ("offset", "歌词水平偏移", -400., 400., 2., "px"),
            Cover => ("cover", "封面尺寸", 60., 110., 1., "%"),
            Radius => ("radius", "封面圆角", 0., 64., 1., "px"),
            TranslationGap => ("translation-gap", "译文间距", 0., 24., 1., "px"),
            Scale => ("scale", "缩放强度", 0., 100., 5., "%"),
            Blur => ("blur", "模糊强度", 0., 100., 5., "%"),
            Cascade => ("cascade", "滚动跟随速度", 0., 100., 5., ""),
        }
    }
    pub fn get(self, a: &Appearance, t: Target) -> f64 {
        let s = a.styles.get(t);
        use Number::*;
        match self {
            Size => s.font_size,
            Weight => f64::from(s.font_weight),
            Leading => s.line_height,
            Opacity => s.opacity,
            Tracking => s.letter_spacing,
            BgOpacity => s.background_opacity,
            Highlight => s.highlight_intensity,
            Inactive => a.inactive_opacity,
            Gap => a.cover_gap,
            Width => a.lyrics_max_width,
            Offset => a.lyrics_offset_x,
            Cover => a.cover_size,
            Radius => a.cover_radius,
            TranslationGap => a.translation_spacing,
            Scale => a.scale_intensity,
            Blur => a.blur_intensity,
            Cascade => a.cascade_speed,
        }
    }
    pub fn set(self, a: &mut Appearance, t: Target, n: f64) {
        let (_, _, lo, hi, step, _) = self.spec();
        let v = (lo + ((n - lo) / step).round() * step).clamp(lo, hi);
        let s = a.styles.get_mut(t);
        use Number::*;
        match self {
            Size => s.font_size = v,
            Weight => s.font_weight = v as u16,
            Leading => s.line_height = v,
            Opacity => s.opacity = v,
            Tracking => s.letter_spacing = v,
            BgOpacity => s.background_opacity = v,
            Highlight => s.highlight_intensity = v,
            Inactive => a.inactive_opacity = v,
            Gap => a.cover_gap = v,
            Width => a.lyrics_max_width = v,
            Offset => a.lyrics_offset_x = v,
            Cover => a.cover_size = v,
            Radius => a.cover_radius = v,
            TranslationGap => a.translation_spacing = v,
            Scale => a.scale_intensity = v,
            Blur => a.blur_intensity = v,
            Cascade => a.cascade_speed = v,
        }
    }
}
#[derive(Clone, Copy)]
pub enum Color {
    Text,
    Surface,
    Highlight,
}
impl Color {
    pub fn value(self, s: &LyricsTextStyle) -> &str {
        match self {
            Self::Text => &s.color,
            Self::Surface => &s.background_color,
            Self::Highlight => &s.highlight_color,
        }
    }
    pub fn set(self, s: &mut LyricsTextStyle, v: String) {
        match self {
            Self::Text => s.color = v,
            Self::Surface => s.background_color = v,
            Self::Highlight => s.highlight_color = v,
        }
    }
}
pub const TARGETS: [(Target, &str, &str, &str); 5] = [
    (Target::Normal, "normal", "普通歌词", "未播放与非当前行"),
    (Target::Active, "active", "当前歌词", "正在播放的主歌词"),
    (
        Target::Harmony,
        "harmony",
        "附属歌词",
        "和声与背景人声，仅在播放时显示",
    ),
    (Target::Translation, "translation", "翻译歌词", "译文行"),
    (
        Target::Romanization,
        "romanization",
        "罗马音",
        "音译行，需在歌词管理中开启",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_presets_and_deleting_an_applied_name_preserves_the_look() {
        let mut p = Profiles::default();
        let a = p.apply("large-type").unwrap();
        assert_eq!(a.styles.active.font_size, 46.);
        assert!(p.add("custom-a".into(), " 夜读 ", &a));
        let mut p = Profiles::read(Some(&serde_json::to_value(p).unwrap()));
        let saved = p.apply("custom-a").unwrap();
        assert_eq!(saved.styles.active.font_size, 46.);
        assert!(p.delete("custom-a"));
        assert_eq!(p.active_id, "default");
        assert!(!p.delete("large-type"));
        assert_eq!(BUILTINS.len(), 5);
    }
    #[test]
    fn profile_limit_reserved_names_and_ttml_alignment_match_source() {
        let mut p = Profiles::default();
        let mut a = Appearance::default();
        assert!(!p.add("x".into(), "   ", &a));
        for i in 0..MAX_CUSTOM {
            assert!(p.add(format!("custom-{i}"), &format!("方案 {i}"), &a));
        }
        assert!(!p.add("overflow".into(), "额外", &a));
        let mut stored = serde_json::to_value(p).unwrap();
        stored["custom"][0]["id"] = "apple-music".into();
        stored["activeId"] = "invalid".into();
        let copy = Profiles::read(Some(&stored));
        assert_eq!(copy.active_id, "default");
        assert_eq!(copy.custom.len(), MAX_CUSTOM - 1);
        use twilight_pages::playing_music::LyricsAlign as Align;
        a.styles.active.align = Align::Right;
        assert_eq!(a.styles.for_format(true).active.align, Align::Center);
        assert_eq!(a.styles.for_format(false).active.align, Align::Right);
    }
    #[test]
    fn numeric_layer_changes_do_not_overwrite_siblings() {
        let mut a = Appearance::default();
        Number::Size.set(&mut a, Target::Active, 35.5);
        assert_eq!(a.styles.active.font_size, 36.);
        assert_eq!(a.styles.normal.font_size, 30.);
        assert_eq!(a.styles.translation.font_size, 22.);
        Number::Offset.set(&mut a, Target::Active, -401.);
        assert_eq!(a.lyrics_offset_x, -400.);
    }
}
