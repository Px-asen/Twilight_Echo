//! Source-compatible quick controls; one debounced patch owns the live preview and disk write.
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use twilight_core::{AppCore, CoreError, CoreResult};
use twilight_pages::playing_music::{
    ALL_LYRICS_STYLE_TARGETS, LyricsAppearanceSettings as Appearance,
};

pub fn apply(current: &Appearance, patch: &Value) -> CoreResult<Appearance> {
    let fields = patch
        .as_object()
        .ok_or_else(|| CoreError::Conflict("歌词设置格式无效".into()))?;
    let mut value = serde_json::to_value(current)?;
    for (key, v) in fields {
        if !matches!(
            key.as_str(),
            "fontFamily"
                | "fontSize"
                | "fontWeight"
                | "lineHeight"
                | "align"
                | "inactiveOpacity"
                | "focusLineCount"
                | "colorMode"
                | "textColor"
                | "activeColor"
                | "karaokeColor"
                | "karaokeEnabled"
        ) {
            return Err(CoreError::Conflict(format!("未知歌词设置：{key}")));
        }
        value[key] = if key == "fontWeight" {
            let weight = v
                .as_f64()
                .ok_or_else(|| CoreError::Conflict("歌词字重必须是数值".into()))?;
            json!((weight.clamp(300., 900.) / 100.).round() as u16 * 100)
        } else {
            v.clone()
        };
    }
    let mut next: Appearance = serde_json::from_value(value)?;
    next.normalize();
    for &target in ALL_LYRICS_STYLE_TARGETS {
        let s = next.styles.get_mut(target);
        if fields.contains_key("fontFamily") {
            s.font_family = next.font_family;
        }
        if fields.contains_key("fontSize") {
            s.font_size = next.font_size;
        }
        if fields.contains_key("align") {
            s.align = next.align;
        }
        if fields.contains_key("colorMode") {
            s.color_mode = next.color_mode;
        }
    }
    if fields.contains_key("fontWeight") {
        next.styles.normal.font_weight = next.font_weight;
        next.styles.active.font_weight = next.font_weight;
    }
    if fields.contains_key("lineHeight") {
        next.styles.normal.line_height = next.line_height;
    }
    if fields.contains_key("textColor") {
        for s in [
            &mut next.styles.normal,
            &mut next.styles.harmony,
            &mut next.styles.translation,
            &mut next.styles.romanization,
        ] {
            s.color = next.text_color.clone();
        }
    }
    if fields.contains_key("activeColor") {
        next.styles.active.color = next.active_color.clone();
    }
    if fields.contains_key("karaokeColor") {
        next.styles.active.highlight_color = next.karaoke_color.clone();
    }
    Ok(next)
}

#[derive(Default)]
pub struct Draft {
    pending: serde_json::Map<String, Value>,
    pub preview: Option<Appearance>,
    due: Option<Instant>,
    pub error: String,
}
impl Draft {
    pub fn dirty(&self) -> bool {
        !self.pending.is_empty()
    }
    pub fn due(&self, now: Instant) -> bool {
        self.due.is_some_and(|t| now >= t)
    }
    pub fn stage(
        &mut self,
        core: &AppCore,
        key: String,
        value: Value,
        now: Instant,
    ) -> CoreResult<Appearance> {
        let current = self.preview.clone().unwrap_or_else(|| {
            Appearance::from_stored(core.settings().snapshot().lyrics_appearance.as_ref())
        });
        let next = apply(&current, &json!({key.clone():value.clone()}))?;
        self.pending.insert(key, value);
        self.preview = Some(next.clone());
        self.error.clear();
        self.due = Some(now + Duration::from_millis(180));
        Ok(next)
    }
    pub fn save(&mut self, core: &AppCore) -> CoreResult<Appearance> {
        self.due = None;
        if self.pending.is_empty() {
            return Ok(Appearance::from_stored(
                core.settings().snapshot().lyrics_appearance.as_ref(),
            ));
        }
        let patch = Value::Object(self.pending.clone());
        let result = core.try_update_settings(|s| {
            let current = Appearance::from_stored(s.lyrics_appearance.as_ref());
            s.lyrics_appearance = Some(serde_json::to_value(apply(&current, &patch)?)?);
            Ok(())
        });
        match result {
            Ok(s) => {
                self.pending.clear();
                self.preview = None;
                self.error.clear();
                Ok(Appearance::from_stored(s.lyrics_appearance.as_ref()))
            }
            Err(e) => {
                self.error = format!("未能保存：{e}");
                Err(e)
            }
        }
    }
}
