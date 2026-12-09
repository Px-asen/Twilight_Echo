//! Editable declarations follow WorkshopParameterDesigner and themeWorkshopEditing.
use crate::locale::{UiLocale, l};
use twilight_theme::{
    ThemeEditorControl, ThemeEditorControlType, ThemeEditorDescriptor, ThemeTone,
    ToneDefaultValues, WorkshopProject,
};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParameterDraft {
    pub original_id: Option<String>,
    pub value: Option<ThemeEditorControl>,
    pub error: String,
}

pub fn new_control(project: &WorkshopProject) -> ThemeEditorControl {
    new_control_for(project, UiLocale::ZhCn)
}

pub fn new_control_for(project: &WorkshopProject, locale: UiLocale) -> ThemeEditorControl {
    let controls = project
        .active_editor()
        .map_or(&[][..], |editor| editor.controls.as_slice());
    let mut number = controls.len() + 1;
    while controls
        .iter()
        .any(|control| control.id == format!("parameter-{number}"))
    {
        number += 1;
    }
    ThemeEditorControl {
        id: format!("parameter-{number}"),
        label: l(locale, "新参数", "New Parameter").into(),
        group: l(locale, "自定义", "Custom").into(),
        r#type: ThemeEditorControlType::Color,
        variable: Some(format!("--workshop-parameter-{number}")),
        token: None,
        slot: None,
        selector: None,
        targets: None,
        defaults: ToneDefaultValues {
            pure_white: "#2563eb".into(),
            dark: "#60a5fa".into(),
        },
        min: None,
        max: None,
        step: None,
        unit: None,
        options: None,
        checked_value: None,
        unchecked_value: None,
        description: None,
    }
}

pub fn validate(
    project: &WorkshopProject,
    original_id: Option<&str>,
    control: &ThemeEditorControl,
) -> Result<(), String> {
    validate_for(project, original_id, control, UiLocale::ZhCn)
}

pub fn validate_for(
    project: &WorkshopProject,
    original_id: Option<&str>,
    control: &ThemeEditorControl,
    locale: UiLocale,
) -> Result<(), String> {
    let controls = project
        .active_editor()
        .map_or(&[][..], |editor| editor.controls.as_slice());
    if controls
        .iter()
        .any(|existing| existing.id == control.id && Some(existing.id.as_str()) != original_id)
    {
        return Err(l(locale, "参数 ID 已存在", "Parameter ID already exists").into());
    }
    if original_id.is_none() && controls.len() >= 512 {
        return Err(l(locale, "最多支持 512 个参数", "Up to 512 parameters supported").into());
    }
    if original_id.is_some_and(|id| id != control.id) {
        return Err(l(
            locale,
            "已保存参数的 ID 不可更改",
            "Saved parameter ID cannot be changed",
        )
        .into());
    }
    let declaration = serde_json::json!({"schemaVersion":1,"controls":[control]});
    if !twilight_theme::normalize_theme_editor_json(&declaration)
        .is_some_and(|editor| editor.controls.len() == 1)
    {
        return Err(l(
            locale,
            "请检查 ID、名称、分组、绑定、选项和数值范围",
            "Check ID, label, group, binding, options, and numeric bounds",
        )
        .into());
    }
    for tone in [ThemeTone::PureWhite, ThemeTone::Dark] {
        let value = control.defaults.for_tone(tone);
        twilight_theme::validate_workshop_value(control, value)
            .map_err(|error| error.to_string())?;
        if let Some(token) = &control.token
            && twilight_theme::normalize_theme_token_value(token, value).is_none()
        {
            return Err(l(
                locale,
                "默认值不符合所绑定的标准参数",
                "Default value does not match the bound host token",
            )
            .into());
        }
    }
    Ok(())
}

pub fn set(project: &mut WorkshopProject, control: ThemeEditorControl) {
    let mut controls = project
        .active_editor()
        .map_or_else(Vec::new, |editor| editor.controls.clone());
    let previous = controls
        .iter()
        .find(|existing| existing.id == control.id)
        .cloned();
    if let Some(existing) = controls
        .iter_mut()
        .find(|existing| existing.id == control.id)
    {
        *existing = control.clone()
    } else {
        controls.push(control.clone());
    }
    for tone in [ThemeTone::PureWhite, ThemeTone::Dark] {
        if previous.as_ref().is_none_or(|previous| {
            previous.defaults.for_tone(tone) != control.defaults.for_tone(tone)
        }) {
            let values = if tone == ThemeTone::Dark {
                &mut project.values.dark
            } else {
                &mut project.values.pure_white
            };
            values.insert(
                control.id.clone(),
                control.defaults.for_tone(tone).to_string(),
            );
        }
    }
    project.editor = Some(ThemeEditorDescriptor {
        schema_version: 1,
        controls,
    });
}

pub fn remove(project: &mut WorkshopProject, id: &str) {
    let mut controls = project
        .active_editor()
        .map_or_else(Vec::new, |editor| editor.controls.clone());
    controls.retain(|control| control.id != id);
    project.editor = Some(ThemeEditorDescriptor {
        schema_version: 1,
        controls,
    });
    for values in [&mut project.values.pure_white, &mut project.values.dark] {
        for key in [
            id.to_string(),
            format!("{id}.local"),
            format!("{id}.streaming"),
        ] {
            values.shift_remove(&key);
        }
    }
    if let Some(unlinked) = &mut project.unlinked {
        unlinked.shift_remove(id);
    }
}

pub fn change_type(control: &mut ThemeEditorControl, kind: ThemeEditorControlType) {
    let (light, dark) = match kind {
        ThemeEditorControlType::Color => ("#2563eb", "#60a5fa"),
        ThemeEditorControlType::Number => ("16px", "16px"),
        ThemeEditorControlType::Select => ("soft", "soft"),
        ThemeEditorControlType::Boolean => ("1", "1"),
        ThemeEditorControlType::Image => ("none", "none"),
        ThemeEditorControlType::Text => ("normal", "normal"),
    };
    control.r#type = kind;
    control.variable = Some("--workshop-custom".into());
    control.token = None;
    control.slot = None;
    control.defaults = ToneDefaultValues {
        pure_white: light.into(),
        dark: dark.into(),
    };
    control.min = (kind == ThemeEditorControlType::Number).then_some(0.);
    control.max = (kind == ThemeEditorControlType::Number).then_some(100.);
    control.step = (kind == ThemeEditorControlType::Number).then_some(1.);
    control.unit = (kind == ThemeEditorControlType::Number).then(|| "px".into());
    control.options =
        (kind == ThemeEditorControlType::Select).then(|| vec!["soft".into(), "solid".into()]);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn declarations_keep_base_snapshot_and_remove_split_values() {
        let mut project = WorkshopProject::new("parameter-project", "参数", None);
        let mut control = new_control(&project);
        project.base.editor = Some(ThemeEditorDescriptor {
            schema_version: 1,
            controls: vec![control.clone()],
        });
        let base = project.base.clone();
        assert!(
            validate(&project, None, &control)
                .unwrap_err()
                .contains("已存在")
        );
        control.defaults.dark = "#91aaff".into();
        validate(&project, Some(&control.id), &control).unwrap();
        set(&mut project, control.clone());
        assert_eq!(project.values.dark[&control.id], "#91aaff");
        assert_eq!(project.base, base);
        project
            .values
            .dark
            .insert(format!("{}.local", control.id), "#fff".into());
        remove(&mut project, &control.id);
        assert!(project.active_editor().unwrap().controls.is_empty());
        assert!(project.values.dark.is_empty());
        assert_eq!(project.base, base);
        control.token = Some("color.primary.500".into());
        control.variable = None;
        control.defaults.dark = "16px".into();
        assert!(validate(&project, None, &control).is_err());
    }
}
