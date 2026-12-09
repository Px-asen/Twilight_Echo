//! Preserve the complete portable theme when opening a .TEP in the editor.
use super::*;
use twilight_theme::WorkshopBase;

pub(super) fn tep_project(bytes: &[u8]) -> Result<ThemeImportPayload, String> {
    let package = parse_tep_theme_package(bytes).map_err(|e| e.to_string())?;
    let theme = package
        .themes
        .first()
        .ok_or_else(|| "主题插件没有可编辑的主题".to_string())?;
    let base = WorkshopBase {
        plugin_id: Some(package.manifest.id.clone()),
        theme_id: Some(theme.id.clone()),
        version: Some(package.manifest.version.clone()),
        digest: Some(package.package_sha256),
        author: package.manifest.author.clone(),
        license: package.manifest.license.clone(),
        notices: package.attribution.and_then(|value| {
            value.as_object().map(|object| {
                object
                    .iter()
                    .map(|(key, value)| {
                        (
                            key.clone(),
                            value
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| value.to_string()),
                        )
                    })
                    .collect()
            })
        }),
        css: theme.stylesheet_css.clone().unwrap_or_default(),
        variables: theme.variables.clone().unwrap_or_default(),
        structured: theme.structured.clone(),
        editor: theme.editor.clone(),
    };
    let mut project = WorkshopProject::new(
        format!("ws-{}", uuid::Uuid::new_v4()),
        theme.name.clone(),
        Some(base),
    );
    project.author = package.manifest.author;
    project.description = theme
        .description
        .clone()
        .unwrap_or(package.manifest.description);
    project.version = package.manifest.version;
    project.updated_at = chrono::Utc::now().to_rfc3339();
    Ok(ThemeImportPayload::TepPackage {
        project,
        plugin_id: package.manifest.id,
        theme_id: theme.id.clone(),
        name: theme.name.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imported_tep_retains_both_tones_modes_and_editor_metadata() {
        let mut project = WorkshopProject::new("import-roundtrip", "带有中文的主题", None);
        project.author = "作者".into();
        project.description = "双态完整主题".into();
        project
            .tokens
            .pure_white
            .insert("color.primary.500".into(), "#7341a9".into());
        project
            .tokens
            .dark
            .insert("color.primary.500".into(), "#e4bbfa".into());
        let mut modes = ThemeModes::default();
        modes.player = Some(twilight_theme::PlayerModeSettings {
            layout: Some(twilight_theme::ThemePlayerLayout::LyricsFocus),
            ..Default::default()
        });
        project.modes = Some(modes);
        let original = compile_workshop_theme(&project).unwrap();
        let bytes = write_workshop_tep_archive(&project).unwrap();
        let ThemeImportPayload::TepPackage {
            project: imported, ..
        } = tep_project(&bytes).unwrap()
        else {
            panic!("wrong payload")
        };
        let compiled = compile_workshop_theme(&imported).unwrap();
        assert_eq!(compiled.structured, original.structured);
        assert_eq!(imported.name, project.name);
        assert_eq!(imported.author, project.author);
        assert_eq!(imported.description, project.description);
        assert_eq!(
            imported.base.editor,
            parse_tep_theme_package(&bytes).unwrap().themes[0].editor
        );
    }
}
