//! String-preserving edits used by the original Workshop parameter controls.
use super::workshop_context_data as data;
use twilight_theme::{
    ThemeEditorControl, ThemeTokenDefinition, ThemeTone, WorkshopProject, workshop_control_key,
};

pub const SHADOW_CHOICES: &[(&str, &str)] = &[
    ("无阴影", "none"),
    ("轻微", "0 2px 8px rgba(0, 0, 0, 0.12)"),
    ("柔和", "0 10px 28px rgba(0, 0, 0, 0.2)"),
    ("明显", "0 20px 54px rgba(0, 0, 0, 0.35)"),
];
pub const EASING_CHOICES: &[(&str, &str)] = &[
    ("匀速", "linear"),
    ("平滑", "cubic-bezier(0.4, 0, 0.2, 1)"),
    ("轻快", "cubic-bezier(0.22, 1, 0.36, 1)"),
];

pub fn apply_palette(project: &mut WorkshopProject, tone: ThemeTone, color: &str) {
    let background = project
        .tokens
        .for_tone(tone)
        .get("surface.app")
        .map(String::as_str)
        .unwrap_or(tone.default_canvas());
    let overrides =
        twilight_theme::create_theme_accent_token_overrides(color, tone, background, false);
    project.tokens.for_tone_mut(tone).extend(overrides);
}

#[cfg(test)]
mod palette_contract_tests {
    use super::*;
    #[test]
    fn workshop_palette_matches_original_tones_and_preserves_personal_values() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../scripts/fixtures/gpui-workshop-palette-base.json"
        ))
        .unwrap();
        let mut project: WorkshopProject =
            serde_json::from_value(fixture["project"].clone()).unwrap();
        let personal_editor = project.editor.clone();
        for (tone, color, name) in [
            (ThemeTone::PureWhite, "#7c3aed", "palette-light-applied"),
            (ThemeTone::Dark, "#fb7185", "palette-dark-applied"),
        ] {
            apply_palette(&mut project, tone, color);
            let expected = fixture["states"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["name"] == name)
                .unwrap();
            assert_eq!(
                serde_json::to_value(&project.tokens).unwrap(),
                expected["tokens"]
            );
            assert_eq!(
                serde_json::to_value(&project.values).unwrap(),
                expected["values"]
            );
            assert_eq!(
                project.editor, personal_editor,
                "palette changed personal declarations"
            );
        }
    }
}

pub fn number(value: &str) -> f64 {
    let value = value.trim_start();
    let mut end = value
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit() && !matches!(c, '.' | '+' | '-' | 'e' | 'E'))
        .map_or(value.len(), |(i, _)| i);
    while end > 0 {
        if let Ok(number) = value[..end].parse::<f64>() {
            return number;
        }
        end -= 1;
    }
    0.
}

pub fn number_text(value: f64) -> String {
    let mut value = format!("{value:.6}");
    while value.ends_with('0') {
        value.pop();
    }
    if value.ends_with('.') {
        value.pop();
    }
    if value == "-0" { "0".into() } else { value }
}

pub fn number_unit(control: &ThemeEditorControl) -> String {
    control.unit.clone().unwrap_or_else(|| {
        let value = &control.defaults.pure_white;
        let start = value
            .char_indices()
            .rev()
            .find(|(_, c)| !c.is_ascii_alphabetic() && *c != '%')
            .map_or(0, |(i, c)| i + c.len_utf8());
        value[start..].to_owned()
    })
}

fn color_spans(value: &str) -> Vec<std::ops::Range<usize>> {
    let lower = value.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let remaining = &lower[i..];
        let end = if bytes[i] == b'#' {
            let n = bytes[i + 1..]
                .iter()
                .take_while(|b| b.is_ascii_hexdigit())
                .count();
            (3..=8).contains(&n).then_some(i + n + 1)
        } else if remaining.starts_with("rgb(") || remaining.starts_with("rgba(") {
            remaining
                .find(')')
                .filter(|end| !remaining[remaining.find('(').unwrap() + 1..*end].contains('('))
                .map(|end| i + end + 1)
        } else if remaining.starts_with("transparent") {
            Some(i + 11)
        } else {
            None
        };
        if let Some(end) = end {
            spans.push(i..end);
            i = end;
        } else {
            i += value[i..].chars().next().unwrap().len_utf8();
        }
    }
    spans
}

pub fn gradient_colors(value: &str) -> Vec<String> {
    color_spans(value)
        .into_iter()
        .map(|span| value[span].to_owned())
        .collect()
}

pub fn replace_gradient_color(value: &str, index: usize, color: &str) -> String {
    let Some(span) = color_spans(value).into_iter().nth(index) else {
        return value.into();
    };
    format!("{}{}{}", &value[..span.start], color, &value[span.end..])
}

pub fn gradient_angle(value: &str) -> f64 {
    let direction = value
        .strip_prefix("linear-gradient(")
        .and_then(|s| s.split_once(','))
        .map(|(s, _)| s.trim())
        .unwrap_or_default();
    if direction.ends_with("deg") {
        return number(direction);
    }
    match direction {
        "to top" => 0.,
        "to right" => 90.,
        "to left" => 270.,
        _ => 180.,
    }
}

pub fn replace_gradient_angle(value: &str, angle: f64) -> String {
    let Some(rest) = value.strip_prefix("linear-gradient(") else {
        return value.into();
    };
    let rest = rest.trim_start();
    let rest = rest
        .split_once(',')
        .filter(|(first, _)| first.trim().ends_with("deg") || first.trim().starts_with("to "))
        .map_or(rest, |(_, rest)| rest.trim_start());
    format!("linear-gradient({}deg, {rest}", number_text(angle))
}

pub fn filter_value(value: &str, name: &str, fallback: f64) -> f64 {
    value
        .find(&format!("{name}("))
        .and_then(|i| {
            let raw = &value[i + name.len() + 1..];
            let len = raw
                .bytes()
                .take_while(|b| b.is_ascii_digit() || *b == b'.')
                .count();
            raw[..len].parse().ok()
        })
        .unwrap_or(fallback)
}

pub fn replace_filter(value: &str, name: &str, unit: &str, number: f64) -> String {
    let next = format!("{name}({}{unit})", number_text(number));
    if let Some(start) = value.find(&format!("{name}("))
        && let Some(end) = value[start..].find(')')
    {
        format!("{}{next}{}", &value[..start], &value[start + end + 1..])
    } else if value == "none" {
        next
    } else {
        format!("{value} {next}").trim().to_owned()
    }
}

pub fn token_label(token: &ThemeTokenDefinition) -> String {
    let label = match token.id {
        "background.overlayOpacity" => "背景遮暗程度",
        "shell.control.text" => "窗口按钮颜色",
        "shell.control.hoverSurface" => "窗口按钮指向时的底色",
        "navigation.indicator" => "当前菜单标记",
        "library.selection.indicator" => "选中歌曲标记",
        "library.titleOverlayOpacity" => "标题底色不透明度",
        "material.surfaceOpacity" => "面板不透明度",
        "material.cardSaturation" => "卡片色彩鲜艳度",
        "typography.rounded" => "歌词字体",
        "typography.sans" => "正文字体",
        "typography.metaWeight" => "辅助文字粗细",
        "surface.player" => "播放页纯色底色",
        "playback.backdrop.tempo" => "流体光影流转周期",
        "playback.cover.scale" => "封面缩放比例",
        "playback.stage.spread" => "封面与歌词间距",
        "playback.stage.span" => "播放舞台展开度",
        "playback.cover.surface" => "封面底色",
        "playback.cover.border" => "封面外框颜色",
        "playback.lyrics.karaoke" => "逐字歌词高亮",
        "playback.lyrics.density" => "歌词行距间隔",
        "playback.lyrics.activeScale" => "当前歌词放大比例",
        "playback.lyrics.inactiveOpacity" => "未唱歌词不透明度",
        "playback.lyrics.inactiveBlur" => "远端歌词景深模糊",
        "playback.backdrop.scrim" => "播放页背景遮暗",
        "motion.enter" => "进入动画节奏",
        "motion.soft" => "切换动画节奏",
        "color.neutral.50" => "底层背景",
        "color.neutral.200" => "细边框颜色",
        "color.neutral.300" => "明显边框颜色",
        "color.neutral.700" => "辅助正文颜色",
        _ => token.label,
    };
    [
        ("媒体库页面表面", "媒体库背景"),
        ("媒体库列表", "歌曲列表"),
        ("媒体库行", "歌曲"),
        ("媒体库选中", "选中歌曲"),
        ("主强调色", "主题色"),
        ("字重", "文字粗细"),
        ("悬浮", "指向时"),
        ("准线", "参考线"),
        ("表面", "底色"),
        ("令牌", "外观值"),
    ]
    .into_iter()
    .fold(label.to_owned(), |label, (from, to)| {
        label.replace(from, to)
    })
}

pub fn filtered_keys(
    project: &WorkshopProject,
    tone: ThemeTone,
    group: &str,
    search: &str,
    modified: bool,
    target: &str,
) -> (Vec<String>, Vec<String>) {
    let tokens = data::group_tokens(group, search)
        .into_iter()
        .filter(|t| !modified || project.tokens.for_tone(tone).contains_key(t.id))
        .map(|t| t.id.to_owned())
        .collect();
    let controls = data::group_controls(project, group, search)
        .into_iter()
        .map(|c| workshop_control_key(c, project.unlinked.as_ref(), target))
        .filter(|key| !modified || project.values.for_tone(tone).contains_key(key))
        .collect();
    (tokens, controls)
}

pub fn reset_filtered(
    project: &mut WorkshopProject,
    tone: ThemeTone,
    keys: &(Vec<String>, Vec<String>),
) {
    for id in &keys.0 {
        project.tokens.for_tone_mut(tone).shift_remove(id);
    }
    for id in &keys.1 {
        project.values.for_tone_mut(tone).shift_remove(id);
    }
}

pub fn copy_filtered(
    project: &mut WorkshopProject,
    tone: ThemeTone,
    keys: &(Vec<String>, Vec<String>),
    target: &str,
    group: &str,
) {
    let other = if tone == ThemeTone::PureWhite {
        ThemeTone::Dark
    } else {
        ThemeTone::PureWhite
    };
    for id in &keys.0 {
        if let Some(value) = project.tokens.for_tone(tone).get(id).cloned() {
            project.tokens.for_tone_mut(other).insert(id.clone(), value);
        } else {
            project.tokens.for_tone_mut(other).shift_remove(id);
        }
    }
    let controls: Vec<_> = project
        .active_editor()
        .into_iter()
        .flat_map(|editor| &editor.controls)
        .filter_map(|c| {
            let key = workshop_control_key(c, project.unlinked.as_ref(), target);
            keys.1
                .contains(&key)
                .then(|| (key, data::control_value(project, c, tone, target)))
        })
        .collect();
    for (key, value) in controls {
        project.values.for_tone_mut(other).insert(key, value);
    }
    if group == "图层与蒙版"
        && let Some(layers) = &mut project.layers
    {
        *layers.for_tone_mut(other) = layers.for_tone(tone).clone();
    }
}

pub fn toggle_link(project: &mut WorkshopProject, control: &ThemeEditorControl, target: &str) {
    let linked = project
        .unlinked
        .as_ref()
        .and_then(|v| v.get(&control.id))
        .copied()
        .unwrap_or(false);
    for tone in [ThemeTone::PureWhite, ThemeTone::Dark] {
        let key = if linked {
            format!("{}.{target}", control.id)
        } else {
            control.id.clone()
        };
        let value = project
            .values
            .for_tone(tone)
            .get(&key)
            .cloned()
            .unwrap_or_else(|| control.defaults.for_tone(tone).into());
        let values = project.values.for_tone_mut(tone);
        if linked {
            values.insert(control.id.clone(), value);
            values.shift_remove(&format!("{}.local", control.id));
            values.shift_remove(&format!("{}.streaming", control.id));
        } else {
            values.insert(format!("{}.local", control.id), value.clone());
            values.insert(format!("{}.streaming", control.id), value);
        }
    }
    let unlinked = project.unlinked.get_or_insert_with(Default::default);
    if linked {
        unlinked.shift_remove(&control.id);
    } else {
        unlinked.insert(control.id.clone(), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parameter_gradient_changes_preserve_every_stop_and_offset() {
        let value =
            "linear-gradient(to right, #1234 0%, rgba(40, 60, 80, 0.5) 35%, transparent 100%)";
        assert_eq!(
            gradient_colors(value),
            ["#1234", "rgba(40, 60, 80, 0.5)", "transparent"]
        );
        assert_eq!(gradient_angle(value), 90.);
        assert_eq!(
            replace_gradient_color(value, 1, "#abcdef"),
            "linear-gradient(to right, #1234 0%, #abcdef 35%, transparent 100%)"
        );
        assert_eq!(
            replace_gradient_angle(value, 45.),
            "linear-gradient(45deg, #1234 0%, rgba(40, 60, 80, 0.5) 35%, transparent 100%)"
        );
        assert_eq!(
            replace_gradient_angle("linear-gradient(#123, #456)", 270.),
            "linear-gradient(270deg, #123, #456)"
        );
    }
    #[test]
    fn parameter_filter_changes_preserve_unrelated_functions() {
        assert_eq!(
            replace_filter(
                "blur(2px) saturate(1.22) brightness(0.52)",
                "blur",
                "px",
                12.
            ),
            "blur(12px) saturate(1.22) brightness(0.52)"
        );
        assert_eq!(
            replace_filter("none", "brightness", "", 0.57),
            "brightness(0.57)"
        );
        assert_eq!(
            replace_filter("contrast(2)", "blur", "px", 5.),
            "contrast(2) blur(5px)"
        );
        assert_eq!(filter_value("brightness(0.52)", "brightness", 1.), 0.52);
    }
    #[test]
    fn parameter_filtered_actions_and_split_values_keep_other_data() {
        let mut p = twilight_theme::create_workshop_template("parameter-test", "minimal").unwrap();
        p.editor = Some(
            serde_json::from_str(include_str!(
                "../../../../../scripts/fixtures/gpui-workshop-parameters.json"
            ))
            .unwrap(),
        );
        p.values
            .pure_white
            .insert("sample-select".into(), "strong".into());
        p.values
            .pure_white
            .insert("sample-flag".into(), "on".into());
        let keys = filtered_keys(
            &p,
            ThemeTone::PureWhite,
            "导航",
            "sample-select",
            false,
            "local",
        );
        copy_filtered(&mut p, ThemeTone::PureWhite, &keys, "local", "导航");
        reset_filtered(&mut p, ThemeTone::PureWhite, &keys);
        assert_eq!(p.values.dark["sample-select"], "strong");
        assert_eq!(p.values.pure_white["sample-flag"], "on");
        assert!(!p.values.pure_white.contains_key("sample-select"));
        let control = p.editor.as_ref().unwrap().controls[0].clone();
        assert_eq!(number_unit(&control), "px");
        toggle_link(&mut p, &control, "local");
        assert_eq!(p.values.dark["sample-number.streaming"], "24px");
        p.values
            .pure_white
            .insert("sample-number.streaming".into(), "33.5px".into());
        toggle_link(&mut p, &control, "streaming");
        assert_eq!(p.values.pure_white["sample-number"], "33.5px");
        assert!(!p.values.pure_white.contains_key("sample-number.local"));
    }

    #[test]
    fn parameter_layer_group_copy_replaces_the_other_tone_only_for_that_group() {
        use twilight_theme::{
            WorkshopLayer, WorkshopLayerKind, WorkshopSurface, WorkshopToneLayers,
        };
        let mut p = twilight_theme::create_workshop_template("copy-layers", "minimal").unwrap();
        let light = WorkshopLayer::new("light", WorkshopLayerKind::Gradient);
        let dark = WorkshopLayer::new("dark", WorkshopLayerKind::Image);
        let mut layers = WorkshopToneLayers::default();
        layers
            .pure_white
            .insert(WorkshopSurface::App, vec![light.clone()]);
        layers
            .dark
            .insert(WorkshopSurface::Player, vec![dark.clone()]);
        p.layers = Some(layers.clone());
        let keys = (vec![], vec![]);
        copy_filtered(&mut p, ThemeTone::PureWhite, &keys, "local", "导航");
        assert_eq!(p.layers.as_ref(), Some(&layers));
        copy_filtered(&mut p, ThemeTone::PureWhite, &keys, "local", "图层与蒙版");
        let copied = p.layers.as_mut().unwrap();
        assert_eq!(copied.pure_white, copied.dark);
        assert_eq!(copied.dark[&WorkshopSurface::App], vec![light]);
        assert!(!copied.dark.contains_key(&WorkshopSurface::Player));
        copied.dark.insert(WorkshopSurface::Player, vec![dark]);
        copy_filtered(&mut p, ThemeTone::Dark, &keys, "local", "图层与蒙版");
        let copied = p.layers.as_ref().unwrap();
        assert_eq!(copied.pure_white, copied.dark);
    }
}
