//! Workshop toolbar choices follow the original contextual editor, independently of Studio.

use super::model::{AppearancePartId, WorkshopTool, is_simple_workshop_token, workshop_token_group};
use twilight_theme::{
    THEME_TOKEN_DEFINITIONS, ThemeAssetType, ThemeEditorControl, ThemeEditorControlType,
    ThemeTokenDefinition, ThemeTokenGroup, ThemeTokenKind, ThemeTone, WorkshopProject,
    get_theme_token_definition, parse_theme_rgb, theme_rgb_to_hex, workshop_control_key,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkshopColorOption {
    pub id: String,
    pub label: String,
    pub value: String,
}

pub fn context_group(part: AppearancePartId) -> &'static str {
    use AppearancePartId::*;
    match part {
        InnerPanel | OuterPanel | Background => "背景",
        Controls | Navigation | Material => "导航",
        PlayerBar | PlayerPage => "播放栏",
        Card => "卡片",
        GlobalFont => "字体",
        Overview | AppearanceTheme => "配色",
    }
}

/// Opening an auxiliary tool changes the original editor's group; closing it
/// preserves that group until another part or group is selected.
pub fn tool_group(tool: WorkshopTool, part: AppearancePartId) -> Option<&'static str> {
    Some(match tool {
        WorkshopTool::Project => "项目",
        WorkshopTool::Assets => "素材库",
        WorkshopTool::Layers | WorkshopTool::LayerProperties => "图层与蒙版",
        WorkshopTool::Parameters => "参数设计器",
        WorkshopTool::Css => "高级 CSS",
        WorkshopTool::Skin => "背景皮肤",
        WorkshopTool::Context => context_group(part),
        WorkshopTool::Diagnostics | WorkshopTool::PreviewOptions | WorkshopTool::All => return None,
    })
}

pub fn can_reset_group(project: &WorkshopProject, group: &str) -> bool {
    !project.id.is_empty() && !matches!(group, "项目" | "素材库" | "图层与蒙版" | "参数设计器" | "高级 CSS")
}

pub fn token_paused(token: &ThemeTokenDefinition) -> bool {
    matches!(token.group, ThemeTokenGroup::Shape | ThemeTokenGroup::Layout)
        || token.id.to_ascii_lowercase().contains("radius")
}

pub fn control_paused(control: &ThemeEditorControl) -> bool {
    control.token.as_deref().and_then(get_theme_token_definition).is_some_and(token_paused)
        || format!("{} {}", control.id, control.label).to_ascii_lowercase().contains("radius")
        || control.id.contains("圆角")
        || control.label.contains("圆角")
}

fn title_bar_control(control: &ThemeEditorControl) -> bool {
    let target = format!("{} {}", control.selector.as_deref().unwrap_or_default(), control.group);
    target.contains("title-bar") || target.contains("标题栏")
}

pub fn control_value(
    project: &WorkshopProject,
    control: &ThemeEditorControl,
    tone: ThemeTone,
    target: &str,
) -> String {
    project.values.for_tone(tone)
        .get(&workshop_control_key(control, project.unlinked.as_ref(), target))
        .cloned()
        .unwrap_or_else(|| control.defaults.for_tone(tone).to_owned())
}

pub fn token_value(
    project: &WorkshopProject,
    token: &ThemeTokenDefinition,
    tone: ThemeTone,
) -> String {
    project.tokens.for_tone(tone).get(token.id)
        .or_else(|| project.base.structured.as_ref()
            .and_then(|base| base.variants().for_tone(tone))
            .and_then(|variant| variant.tokens.get(token.id)))
        .cloned()
        .unwrap_or_else(|| token.default_for(tone).to_owned())
}

pub fn color_tokens(part: AppearancePartId) -> Vec<&'static ThemeTokenDefinition> {
    use AppearancePartId::*;
    THEME_TOKEN_DEFINITIONS.iter().filter(|token| {
        if token.kind != ThemeTokenKind::Color {
            return false;
        }
        match part {
            Navigation => token.surface == "navigation",
            PlayerBar => token.surface == "playerBar",
            PlayerPage => token.surface == "player" || token.id == "surface.player",
            Card => token.surface == "card",
            Background => token.id == "surface.app" || token.surface == "app-background",
            Material | GlobalFont => matches!(token.id, "color.neutral.900" | "color.neutral.700"),
            _ => is_simple_workshop_token(token.id) && workshop_token_group(token) == "配色",
        }
    }).collect()
}

pub fn color_options(
    project: &WorkshopProject,
    part: AppearancePartId,
    tone: ThemeTone,
    target: &str,
) -> Vec<WorkshopColorOption> {
    let group = context_group(part);
    let mut result: Vec<_> = project.active_editor().into_iter()
        .flat_map(|editor| &editor.controls)
        .filter(|control| control.r#type == ThemeEditorControlType::Color
            && if part == AppearancePartId::Material {
                title_bar_control(control)
            } else {
                control.group == group || group == "配色"
            })
        .map(|control| WorkshopColorOption {
            id: format!("control:{}", control.id),
            label: control.label.clone(),
            value: control_value(project, control, tone, target),
        }).collect();
    result.extend(color_tokens(part).into_iter().map(|token| WorkshopColorOption {
        id: format!("token:{}", token.id),
        label: if matches!(part, AppearancePartId::Material | AppearancePartId::GlobalFont) {
            format!("共用{}", token.label)
        } else { token.label.to_owned() },
        value: token_value(project, token, tone),
    }));
    result
}

pub fn selected_color(options: &[WorkshopColorOption], previous: &str) -> String {
    options.iter().find(|option| option.id == previous)
        .or_else(|| options.first()).map(|option| option.id.clone()).unwrap_or_default()
}

pub fn image_control(
    project: &WorkshopProject,
    part: AppearancePartId,
) -> Option<&ThemeEditorControl> {
    let group = context_group(part);
    project.active_editor()?.controls.iter().find(|control| {
        control.r#type == ThemeEditorControlType::Image && !control_paused(control)
            && if part == AppearancePartId::Material {
                title_bar_control(control)
            } else {
                control.group == group || (part == AppearancePartId::Navigation
                    && control.slot.is_some_and(|slot| slot.as_str().starts_with("navigation.")))
            }
    })
}

pub fn material_control(
    project: &WorkshopProject,
    part: AppearancePartId,
) -> Option<&ThemeEditorControl> {
    let group = context_group(part);
    project.active_editor()?.controls.iter().find(|control| {
        let name = format!("{} {}", control.id, control.label).to_ascii_lowercase();
        control.r#type == ThemeEditorControlType::Select && !control_paused(control)
            && (name.contains("material") || name.contains("材质"))
            && if part == AppearancePartId::Material {
                title_bar_control(control)
            } else { control.group == group }
    })
}

pub fn image_selection(project: &WorkshopProject, value: &str) -> String {
    if value == "none" {
        return "none".into();
    }
    project.assets.iter().flatten()
        .find(|asset| asset.r#type == ThemeAssetType::Image && value.contains(&asset.data_url))
        .map(|asset| asset.id.clone()).unwrap_or_else(|| "current".into())
}

pub fn image_value(project: &WorkshopProject, selection: &str) -> Option<String> {
    if selection == "none" {
        return Some("none".into());
    }
    project.assets.iter().flatten()
        .find(|asset| asset.r#type == ThemeAssetType::Image && asset.id == selection)
        .map(|asset| format!("url('{}')", asset.data_url))
}

/// The HTML colour picker replaces RGB and retains the original rounded opacity percentage.
pub fn replace_color_rgb(previous: &str, hex: &str) -> Option<String> {
    if !(previous.starts_with('#') || previous.starts_with("rgb(")
        || previous.starts_with("rgba(") || previous == "transparent") {
        return None;
    }
    let old = parse_theme_rgb(previous)?;
    let next = parse_theme_rgb(hex)?;
    let alpha = (old.a * 100.).round() / 100.;
    if alpha == 1. {
        Some(theme_rgb_to_hex(next))
    } else {
        Some(format!("rgba({}, {}, {}, {alpha})", next.r.round(), next.g.round(), next.b.round()))
    }
}

pub fn group_tokens(group: &str, search: &str) -> Vec<&'static ThemeTokenDefinition> {
    THEME_TOKEN_DEFINITIONS.iter().filter(|token| !token_paused(token)
        && (group == "标准外观" || !search.is_empty() || workshop_token_group(token) == group)
        && format!("{} {}",token.id,token.label).to_lowercase().contains(&search.to_lowercase())).collect()
}

pub fn group_controls<'a>(project: &'a WorkshopProject, group: &str, search: &str) -> Vec<&'a ThemeEditorControl> {
    project.active_editor().into_iter().flat_map(|editor| &editor.controls).filter(|control| !control_paused(control)
        && (!search.is_empty() || control.group == group || (group == "配色" && control.r#type == ThemeEditorControlType::Color))
        && format!("{} {} {} {}",control.id,control.label,control.group,control.description.as_deref().unwrap_or_default()).to_lowercase().contains(&search.to_lowercase())).collect()
}

pub fn reset_group(project: &mut WorkshopProject, tone: ThemeTone, group: &str) {
    if !can_reset_group(project, group) { return; }
    let tokens: Vec<_> = group_tokens(group, "").into_iter().map(|token|token.id).collect();
    let controls: Vec<_> = group_controls(project, group, "").into_iter()
        .map(|control|workshop_control_key(control,project.unlinked.as_ref(),"local")).collect();
    for id in tokens {project.tokens.for_tone_mut(tone).shift_remove(id);}
    for id in controls {project.values.for_tone_mut(tone).shift_remove(&id);}
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_theme::{ThemeEditorDescriptor, create_workshop_template};

    #[test]
    fn reset_follows_the_editor_group_and_preserves_auxiliary_project_data() {
        let mut project=declared_project();
        project.tokens.for_tone_mut(ThemeTone::PureWhite).insert("color.primary.500".into(),"#112233".into());
        let original=project.clone();
        for tool in [WorkshopTool::Project,WorkshopTool::Assets,WorkshopTool::Layers,WorkshopTool::LayerProperties,WorkshopTool::Parameters,WorkshopTool::Css] {
            let group=tool_group(tool,AppearancePartId::Overview).unwrap();
            assert!(!can_reset_group(&project,group));
            reset_group(&mut project,ThemeTone::PureWhite,group);
            assert_eq!(project,original);
        }
        assert_eq!(tool_group(WorkshopTool::Context,AppearancePartId::InnerPanel),Some("背景"));
        assert_eq!(tool_group(WorkshopTool::PreviewOptions,AppearancePartId::Overview),None);
        assert!(can_reset_group(&project,"配色"));
        reset_group(&mut project,ThemeTone::PureWhite,"配色");
        assert!(!project.tokens.for_tone(ThemeTone::PureWhite).contains_key("color.primary.500"));
    }

    fn declared_project() -> WorkshopProject {
        let mut project = create_workshop_template("toolbar-test", "minimal").unwrap();
        project.editor = Some(serde_json::from_value::<ThemeEditorDescriptor>(serde_json::json!({
            "schemaVersion":1,"controls":[
                {"id":"paper","label":"背景颜色","group":"背景","type":"color","variable":"--paper","defaults":{"pureWhite":"rgba(237,245,245,0.6)","dark":"#14282e"}},
                {"id":"image","label":"背景图片","group":"背景","type":"image","variable":"--image","defaults":{"pureWhite":"none","dark":"none"}},
                {"id":"radius-material","label":"圆角材质","group":"卡片","type":"select","defaults":{"pureWhite":"none","dark":"none"},"options":["none"]},
                {"id":"card-material","label":"卡片材质","group":"卡片","type":"select","defaults":{"pureWhite":"none","dark":"none"},"options":["none","blur(12px)"]},
                {"id":"title-color","label":"标题颜色","group":"导航","selector":".title-bar","type":"color","defaults":{"pureWhite":"#fff","dark":"#000"}}
            ]
        })).unwrap());
        project
    }

    #[test]
    fn context_preserves_valid_color_across_part_changes() {
        let project = declared_project();
        let options = color_options(&project, AppearancePartId::InnerPanel, ThemeTone::PureWhite, "local");
        assert_eq!(options[0].id, "control:paper");
        assert_eq!(selected_color(&options, "token:color.primary.500"), "token:color.primary.500");
        assert_eq!(selected_color(&options, "token:navigation.surface"), "control:paper");
        let navigation = color_options(&project, AppearancePartId::Navigation, ThemeTone::PureWhite, "local");
        assert_eq!(navigation.iter().filter(|entry| entry.id.starts_with("token:")).count(), 9);
        assert!(color_tokens(AppearancePartId::PlayerBar).is_empty());
        assert_eq!(selected_color(&[], "control:paper"), "");
    }

    #[test]
    fn title_bar_and_material_controls_follow_the_original_filters() {
        let project = declared_project();
        let title = color_options(&project, AppearancePartId::Material, ThemeTone::PureWhite, "local");
        assert_eq!(title[0].id, "control:title-color");
        assert_eq!(title.len(), 3);
        assert!(title[1].label.starts_with("共用"));
        assert_eq!(material_control(&project, AppearancePartId::Card).unwrap().id, "card-material");
        assert!(material_control(&project, AppearancePartId::InnerPanel).is_none());
        assert_eq!(image_control(&project, AppearancePartId::InnerPanel).unwrap().id, "image");
        assert!(image_control(&project, AppearancePartId::Card).is_none());
    }

    #[test]
    fn direct_rgb_changes_preserve_source_alpha() {
        assert_eq!(replace_color_rgb("rgba(255,255,255,0.94)", "#234567").as_deref(), Some("rgba(35, 69, 103, 0.94)"));
        assert_eq!(replace_color_rgb("rgba(237,245,245,0.6)", "#345678").as_deref(), Some("rgba(52, 86, 120, 0.6)"));
        assert_eq!(replace_color_rgb("transparent", "#345678").as_deref(), Some("rgba(52, 86, 120, 0)"));
        assert_eq!(replace_color_rgb("#fff", "#345678").as_deref(), Some("#345678"));
        assert!(replace_color_rgb("var(--paper)", "#345678").is_none());
    }

    #[test]
    fn image_selection_keeps_none_current_and_assets_distinct() {
        let mut project = declared_project();
        project.assets = Some(serde_json::from_value(serde_json::json!([
            {"id":"image-a","name":"图像","type":"image","dataUrl":"data:image/png;base64,eA==","license":"CC0","source":"fixture"}
        ])).unwrap());
        assert_eq!(image_selection(&project, "none"), "none");
        assert_eq!(image_selection(&project, "url('data:image/png;base64,eA==')"), "image-a");
        assert_eq!(image_selection(&project, "url('https://example.test/unknown.png')"), "current");
        assert_eq!(image_value(&project, "none").as_deref(), Some("none"));
        assert_eq!(image_value(&project, "image-a").as_deref(), Some("url('data:image/png;base64,eA==')"));
        assert!(image_value(&project, "current").is_none());
    }

    #[test]
    fn reset_only_removes_current_group_and_tone() {
        let mut project = declared_project();
        project.tokens.pure_white.insert("navigation.surface".into(),"#234567".into());
        project.tokens.pure_white.insert("surface.card".into(),"#567890".into());
        project.tokens.dark.insert("navigation.surface".into(),"#123456".into());
        project.values.pure_white.insert("title-color".into(),"#456789".into());
        project.values.pure_white.insert("paper".into(),"#abcdef".into());
        reset_group(&mut project,ThemeTone::PureWhite,"导航");
        assert!(!project.tokens.pure_white.contains_key("navigation.surface"));
        assert!(!project.values.pure_white.contains_key("title-color"));
        assert_eq!(project.tokens.pure_white["surface.card"],"#567890");
        assert_eq!(project.tokens.dark["navigation.surface"],"#123456");
        assert_eq!(project.values.pure_white["paper"],"#abcdef");
    }
}

