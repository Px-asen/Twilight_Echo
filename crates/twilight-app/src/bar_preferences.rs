//! Main player bar preferences: one normalized representation for the shell, Settings and Appearance.
//! Only changed leaves are written, so a staged appearance draft cannot overwrite another editor.
use serde_json::{Value, json};
use twilight_core::{AppSettings, CoreError, CoreResult};
use twilight_shell::player_bar::{
    PlayerBarControlId as Control, PlayerBarLayoutSettings as Layout, PlayerBarMode as Shape,
    PlayerBarRegionName as Region, PlayerBarRegions as Regions, PlayerBarVisibility as Visible,
    normalize_player_bar_regions, resolve_player_bar_presentation,
};

pub(super) const SHAPES: [Shape; 3] = [Shape::Standard, Shape::Mini, Shape::Compact];
pub(super) const REGIONS: [Region; 3] = [Region::Left, Region::Center, Region::Right];

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Bar {
    pub shape: Shape,
    pub user_shape: bool,
    pub page_shape: Option<Shape>,
    pub visibility: Visible,
    pub page_visibility: Option<Visible>,
    pub spectrum: bool,
    pub threshold: u32,
    pub delay: u32,
    pub layout: Layout,
}
fn parse<T: serde::de::DeserializeOwned>(v: &Value) -> Option<T> {
    serde_json::from_value(v.clone()).ok()
}
fn integer(v: &Value, default: u32, min: u32, max: u32) -> u32 {
    v.as_f64()
        .map(|x| x.round().clamp(f64::from(min), f64::from(max)) as u32)
        .unwrap_or(default)
}
pub(super) fn wire<T: serde::Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .expect("serializable setting")
        .as_str()
        .expect("string enum")
        .to_string()
}
impl Bar {
    pub fn read(settings: &AppSettings) -> Self {
        Self::from_value(settings.player_bar.as_ref().unwrap_or(&Value::Null))
    }
    fn from_value(b: &Value) -> Self {
        let mut layout = Layout::default();
        for shape in SHAPES {
            let v = &b["layout"][wire(shape)];
            let items = |r: &str| {
                v[r].as_array()
                    .map(|a| a.iter().filter_map(parse::<Control>).collect::<Vec<_>>())
            };
            let regions = normalize_player_bar_regions(
                items("left").as_deref(),
                items("center").as_deref(),
                items("right").as_deref(),
                shape,
            );
            *regions_mut(&mut layout, shape) = regions;
        }
        Self {
            shape: parse(&b["mode"]).unwrap_or_default(),
            user_shape: b["modeSource"] == "user",
            page_shape: parse(&b["playingPageMode"]),
            visibility: parse(&b["visibility"]).unwrap_or_default(),
            page_visibility: if b.get("playingPageVisibility").is_none()
                && b["autoHideOnPlayingPage"] == true
            {
                Some(Visible::AutoHide)
            } else {
                parse(&b["playingPageVisibility"])
            },
            spectrum: b["compactVisualizerEnabled"] != false,
            threshold: integer(&b["revealThresholdPx"], 120, 24, 400),
            delay: integer(&b["hideDelayMs"], 900, 0, 5000),
            layout,
        }
    }
    pub fn json(&self) -> Value {
        json!({"mode":self.shape,"modeSource":if self.user_shape{"user"}else{"theme"},
        "playingPageMode":self.page_shape.map(wire).unwrap_or_else(||"inherit".into()),
        "playingPageVisibility":self.page_visibility.map(wire).unwrap_or_else(||"inherit".into()),
        "visibility":self.visibility,"compactVisualizerEnabled":self.spectrum,"revealThresholdPx":self.threshold,"hideDelayMs":self.delay,"layout":self.layout})
    }
    pub fn apply_shell(
        &self,
        m: &mut twilight_shell::view_model::ShellViewModel,
        theme_shape: Shape,
    ) {
        m.player_bar_mode = if self.user_shape {
            self.shape
        } else {
            theme_shape
        };
        m.playing_page_mode = self.page_shape;
        m.player_bar_visibility = self.visibility;
        m.playing_page_visibility = self.page_visibility;
        m.compact_visualizer_enabled = self.spectrum;
        m.auto_hide_reveal_threshold_px = self.threshold as f32;
        m.auto_hide_delay_ms = self.delay;
        m.player_bar_layout = self.layout.clone();
    }
    pub fn can_auto_hide(&self) -> bool {
        [false, true].into_iter().any(|page| {
            resolve_player_bar_presentation(
                self.shape,
                self.page_shape,
                self.visibility,
                self.page_visibility,
                page,
            )
            .auto_hide
        })
    }
    pub fn edit_layout(&mut self, shape: Shape, op: Arrangement) {
        let regions = regions_mut(&mut self.layout, shape);
        match op {
            Arrangement::Reset => {
                *regions = Layout::default().regions_for(shape).clone();
                return;
            }
            Arrangement::Place(r, id) => {
                for slot in REGIONS {
                    items_mut(regions, slot).retain(|c| *c != id)
                }
                items_mut(regions, r).push(id);
            }
            Arrangement::Step(r, id, step) => {
                let items = items_mut(regions, r);
                if let Some(i) = items.iter().position(|x| *x == id)
                    && let Some(to) = i.checked_add_signed(step)
                    && to < items.len()
                {
                    items.swap(i, to);
                }
            }
            Arrangement::Remove(r, id) => {
                items_mut(regions, r).retain(|x| *x != id);
            }
        }
        *regions = normalize_player_bar_regions(
            Some(&regions.left),
            Some(&regions.center),
            Some(&regions.right),
            shape,
        );
    }
}
#[derive(Clone, Copy)]
pub(super) enum Arrangement {
    Step(Region, Control, isize),
    Remove(Region, Control),
    Place(Region, Control),
    Reset,
}
fn regions_mut(l: &mut Layout, m: Shape) -> &mut Regions {
    match m {
        Shape::Standard => &mut l.standard,
        Shape::Compact => &mut l.compact,
        Shape::Mini => &mut l.mini,
    }
}
fn items_mut(r: &mut Regions, region: Region) -> &mut Vec<Control> {
    match region {
        Region::Left => &mut r.left,
        Region::Center => &mut r.center,
        Region::Right => &mut r.right,
    }
}
pub(super) fn items(r: &Regions, region: Region) -> &[Control] {
    match region {
        Region::Left => &r.left,
        Region::Center => &r.center,
        Region::Right => &r.right,
    }
}
/// Compare against the normalized live document; preserve raw unknown fields beside changed leaves.
pub(super) fn merge(s: &mut AppSettings, base: &Bar, next: &Bar) -> CoreResult<()> {
    let old = base.json();
    let next = next.json();
    if old == next {
        return Ok(());
    }
    let live = Bar::read(s).json();
    let mut raw = s
        .player_bar
        .clone()
        .filter(Value::is_object)
        .unwrap_or_else(|| live.clone());
    fn patch(out: &mut Value, live: &Value, base: &Value, next: &Value) -> CoreResult<()> {
        if base == next {
            return Ok(());
        }
        if let Some(map) = next.as_object() {
            if !out.is_object() {
                *out = json!({})
            }
            for (k, n) in map {
                if base[k] != *n {
                    patch(&mut out[k], &live[k], &base[k], n)?;
                }
            }
        } else {
            if live != base && live != next {
                return Err(CoreError::Conflict(
                    "播放条设置已在其他位置改动，请重新选择".into(),
                ));
            }
            *out = next.clone();
        }
        Ok(())
    }
    patch(&mut raw, &live, &old, &next)?;
    s.player_bar = Some(raw);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_defaults_and_legacy_inputs() {
        let settings = AppSettings::default();
        assert_eq!(
            Bar::read(&settings).json(),
            twilight_core::onboarding::effective_bar(&settings)
        );
        let b = Bar::from_value(
            &json!({"mode":"mini","autoHideOnPlayingPage":true,"hideDelayMs":-50,"revealThresholdPx":408,"layout":{"mini":{"left":["invalid","volume","volume"],"right":["queue","volume"],"center":[]}}}),
        );
        assert!(b.can_auto_hide());
        assert_eq!((b.delay, b.threshold), (0, 400));
        assert_eq!(
            b.layout.mini.left,
            vec![Control::Volume, Control::PlayPause]
        );
        assert_eq!(b.layout.mini.right, vec![Control::Queue]);
        assert_eq!(b.layout.standard, Layout::default().standard);
    }
    #[test]
    fn layout_moves_do_not_switch_shape_or_remove_the_only_transport() {
        let mut b = Bar::from_value(&Value::Null);
        b.edit_layout(
            Shape::Mini,
            Arrangement::Place(Region::Right, Control::PlayPause),
        );
        assert_eq!(b.shape, Shape::Standard);
        assert!(b.layout.mini.left.is_empty());
        assert_eq!(b.layout.mini.right.last(), Some(&Control::PlayPause));
        b.edit_layout(
            Shape::Mini,
            Arrangement::Remove(Region::Right, Control::PlayPause),
        );
        assert_eq!(b.layout.mini.left, [Control::PlayPause]);
        b.edit_layout(Shape::Mini, Arrangement::Reset);
        assert_eq!(b.layout, Layout::default());
    }
    #[test]
    fn staged_save_preserves_external_fields_and_conflict_is_atomic() {
        let mut s = AppSettings {
            player_bar: Some(json!({"future":17,"hideDelayMs":800})),
            ..Default::default()
        };
        let base = Bar::read(&s);
        let mut draft = base.clone();
        draft.shape = Shape::Mini;
        draft.user_shape = true;
        s.player_bar.as_mut().unwrap()["hideDelayMs"] = json!(350);
        merge(&mut s, &base, &draft).unwrap();
        assert_eq!(s.player_bar.as_ref().unwrap()["future"], 17);
        assert_eq!(Bar::read(&s).delay, 350);
        let before = s.player_bar.clone();
        draft.delay = 600;
        assert!(merge(&mut s, &base, &draft).is_err());
        assert_eq!(s.player_bar, before);
    }
}

/// Appearance can stage the shape and this surface's light/dark treatments together.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct EditorValue {
    pub bar: Bar,
    pub materials: [twilight_theme::ComponentMaterialSettings; 2],
}
impl std::ops::Deref for EditorValue {
    type Target = Bar;
    fn deref(&self) -> &Bar {
        &self.bar
    }
}
impl std::ops::DerefMut for EditorValue {
    fn deref_mut(&mut self) -> &mut Bar {
        &mut self.bar
    }
}
impl EditorValue {
    pub fn read(s: &AppSettings) -> Self {
        let layer = s
            .appearance_layers
            .scopes
            .get(&twilight_theme::AppearanceLayerScope::PlayerBar)
            .cloned()
            .unwrap_or_default();
        Self {
            bar: Bar::read(s),
            materials: [layer.light.material, layer.dark.material],
        }
    }
    pub fn write(&self, s: &mut AppSettings, base: &Self) -> CoreResult<()> {
        let BarEditMaterial { light, dark } =
            BarEditMaterial::merge(s, &base.materials, &self.materials)?;
        merge(s, &base.bar, &self.bar)?;
        if base.materials != self.materials {
            let scope = s
                .appearance_layers
                .scopes
                .entry(twilight_theme::AppearanceLayerScope::PlayerBar)
                .or_default();
            scope.light.material = light;
            scope.dark.material = dark;
        }
        Ok(())
    }
}
struct BarEditMaterial {
    light: twilight_theme::ComponentMaterialSettings,
    dark: twilight_theme::ComponentMaterialSettings,
}
impl BarEditMaterial {
    fn merge(
        s: &AppSettings,
        base: &[twilight_theme::ComponentMaterialSettings; 2],
        next: &[twilight_theme::ComponentMaterialSettings; 2],
    ) -> CoreResult<Self> {
        let live = EditorValue::read(s).materials;
        let mut vals = live.clone();
        for i in 0..2 {
            if base[i] == next[i] {
                continue;
            }
            let old = serde_json::to_value(&base[i])?;
            let new = serde_json::to_value(&next[i])?;
            let mut current = serde_json::to_value(&live[i])?;
            for (k, v) in new.as_object().expect("material object") {
                if old[k] != *v {
                    if current[k] != old[k] && current[k] != *v {
                        return Err(CoreError::Conflict("播放栏材质已变化".into()));
                    }
                    current[k] = v.clone();
                }
            }
            vals[i] = serde_json::from_value(current)?;
        }
        let [light, dark] = vals;
        Ok(Self { light, dark })
    }
}

#[cfg(test)]
mod appearance_tests {
    use super::*;
    use twilight_theme::{AppearanceLayerScope as Scope,ComponentMaterialMode as Mode};
    #[test]
    fn apply_bar_and_dark_material_as_one_transaction() {
        let mut settings=AppSettings::default();
        let base=EditorValue::read(&settings);let mut draft=base.clone();
        draft.materials[1].mode=Mode::Frosted;draft.shape=Shape::Mini;draft.user_shape=true;
        settings.appearance_layers.scopes.get_mut(&Scope::PlayerBar).unwrap().light.material.blur=13.;
        draft.write(&mut settings,&base).unwrap();
        let saved=EditorValue::read(&settings);assert_eq!(saved.shape,Shape::Mini);
        assert_eq!(saved.materials[1].mode,Mode::Frosted);assert_eq!(saved.materials[0].blur,13.);
        let mut conflict=base.clone();conflict.shape=Shape::Compact;conflict.materials[0].saturation=140.;
        assert!(conflict.write(&mut settings,&base).is_err());assert_eq!(EditorValue::read(&settings),saved);
    }
}
