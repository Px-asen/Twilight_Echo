//! Project storage is independent from installing a theme, as in WorkshopRepository.
use super::*;

/// Preserve older structured theme variants and window defaults when the first skin is added.
pub(super) fn set_project_layers(project: &mut WorkshopProject, layers: &AppearanceLayersSettings) {
    use twilight_theme::StructuredPluginTheme;
    let base = &mut project.base.structured;
    if !matches!(base, Some(StructuredPluginTheme::V3 { .. })) {
        *base = Some(StructuredPluginTheme::V3 {
            variants: base
                .as_ref()
                .map(|v| v.variants().clone())
                .unwrap_or_default(),
            modes: base.as_ref().and_then(|v| v.modes().cloned()),
            window_defaults: base.as_ref().and_then(|v| v.window_defaults().cloned()),
            layout: None,
            appearance_layers: None,
            appearance: None,
            tone_schedule: None,
            icon_assets: None,
        });
    }
    if let Some(StructuredPluginTheme::V3 {
        appearance_layers,
        appearance,
        ..
    }) = base
    {
        *appearance_layers = Some(layers.clone());
        if let Some(appearance) = appearance {
            appearance.appearance_layers = Some(layers.clone());
        }
    }
}

pub(super) fn load_project_layers(project: &WorkshopProject) -> Option<AppearanceLayersSettings> {
    match project.base.structured.as_ref()? {
        twilight_theme::StructuredPluginTheme::V3 {
            appearance_layers,
            appearance,
            ..
        } => appearance_layers.clone().or_else(|| {
            appearance
                .as_ref()
                .and_then(|v| v.appearance_layers.clone())
        }),
        _ => None,
    }
}

pub(super) fn save_draft(
    data: &Path,
    candidate: &WorkshopProject,
) -> anyhow::Result<WorkshopProject> {
    let report = twilight_theme::diagnose_workshop_project(candidate);
    if let Some(error) = report
        .diagnostics
        .iter()
        .find(|item| matches!(item.code.as_str(), "project.name" | "project.version"))
    {
        anyhow::bail!("{}", error.message);
    }
    let dir = data.join("theme-workshop/projects");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.json", sanitize_id(&candidate.id)));
    let options = JsonFileOptions {
        label: "workshop-project",
        max_bytes: MAX_WORKSHOP_PROJECT_BYTES,
    };
    let previous = load_json_file_with_backup::<Box<WorkshopProject>, _>(&path, options, |_| true)?;
    let previous = match previous {
        JsonFileLoadResult::Loaded(value) | JsonFileLoadResult::Recovered { value, .. } => {
            Some(value)
        }
        _ => None,
    };
    if let Some(previous) = previous {
        anyhow::ensure!(
            previous.revision == candidate.revision,
            "项目已在其他窗口修改，请重新打开或另存副本"
        );
    }
    let mut saved = candidate.clone();
    saved.revision += 1;
    saved.updated_at = chrono::Utc::now().to_rfc3339();
    // Box keeps the prior-file reader's nested serde visitors below the 1 MiB UI stack.
    write_json_value_atomic(&path, &Box::new(saved.clone()), options, |_| true)?;
    Ok(saved)
}

pub(super) fn content_equal(left: &WorkshopProject, right: &WorkshopProject) -> bool {
    let mut left = left.clone();
    left.revision = right.revision;
    left.updated_at = right.updated_at.clone();
    left == *right
}

/// The active applied snapshot is the installed GPUI theme, independent of its editor file.
pub(super) fn delete_draft(
    data: &Path,
    project: &WorkshopProject,
    installed: bool,
) -> anyhow::Result<()> {
    let folder = data.join("theme-workshop/projects");
    let id = sanitize_id(&project.id);
    let path = folder.join(format!("{id}.json"));
    let saved: Box<WorkshopProject> = serde_json::from_slice(&std::fs::read(&path)?)?;
    anyhow::ensure!(
        saved.id == project.id && saved.revision == project.revision,
        "项目已在其他窗口修改，请重新打开或另存副本"
    );
    let applied = folder.join(format!("{id}.applied.json"));
    let mut remove = vec![
        path.with_extension("json.bak"),
        applied.with_extension("json.bak"),
    ];
    if !installed {
        remove.push(applied);
    }
    remove.push(path);
    for file in remove {
        if let Err(e) = std::fs::remove_file(&file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleted_editor_keeps_installed_theme_and_rejects_old_revisions() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let first = save_draft(root, &WorkshopProject::new("kept-theme", "已应用", None)).unwrap();
        save_applied_workshop_snapshot(root, &first).unwrap();
        let mut update = first.clone();
        update.name = "下一版".into();
        let updated = save_draft(root, &update).unwrap();
        assert!(delete_draft(root, &first, true).is_err());
        assert_eq!(load_workshop_projects(root).0[0].name, "下一版");
        delete_draft(root, &updated, true).unwrap();
        let (editors, installed) = load_workshop_projects(root);
        assert!(editors.is_empty());
        assert_eq!(installed.unwrap().name, "已应用");
        assert!(
            !root
                .join("theme-workshop/projects/kept-theme.json.bak")
                .exists()
        );
    }

    #[test]
    fn workshop_skin_persists_by_tone_without_replacing_source_variants() {
        use twilight_theme::{
            StructuredPluginTheme, StructuredPluginVariant, StructuredPluginVariants,
        };
        let dir = tempfile::tempdir().unwrap();
        let mut project = WorkshopProject::new("skin-roundtrip", "双态皮肤", None);
        let mut variant = StructuredPluginVariant {
            tokens: Default::default(),
        };
        variant
            .tokens
            .insert("color.primary.500".into(), "#162b54".into());
        let variants = StructuredPluginVariants {
            pure_white: Some(variant),
            dark: None,
        };
        project.base.structured = Some(StructuredPluginTheme::V2 {
            variants: variants.clone(),
            modes: Some(ThemeModes::default()),
            window_defaults: None,
        });
        let mut layers = default_appearance_layers();
        let pair = layers
            .scopes
            .entry(AppearanceLayerScope::InnerPanel)
            .or_default();
        pair.dark.skin.image = "background://dark.png".into();
        pair.dark.skin.enabled = true;
        let original_light = pair.light.clone();
        set_project_layers(&mut project, &layers);
        let saved = save_draft(dir.path(), &project).unwrap();
        let original = saved.base.structured.as_ref().unwrap();
        assert_eq!(original.variants(), &variants);
        assert!(original.modes().is_some());
        let disk: Box<WorkshopProject> = serde_json::from_slice(
            &std::fs::read(
                dir.path()
                    .join("theme-workshop/projects/skin-roundtrip.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let restored = load_project_layers(&disk).unwrap();
        assert_eq!(
            restored.scopes[&AppearanceLayerScope::InnerPanel].light,
            original_light
        );
        assert_eq!(
            restored.scopes[&AppearanceLayerScope::InnerPanel]
                .dark
                .skin
                .image,
            "background://dark.png"
        );
    }

    #[test]
    fn draft_saves_do_not_activate_and_conflicts_keep_previous_project() {
        let dir = tempfile::tempdir().unwrap();
        let project = WorkshopProject::new("ws-project", "可编辑项目", None);
        let saved = save_draft(dir.path(), &project).unwrap();
        assert_eq!(saved.revision, 1);
        assert!(content_equal(&saved, &project));
        let mut edited = saved.clone();
        // Invalid CSS is an editable draft; publication remains separately gated.
        edited.css = "html { invalid".into();
        let edited = save_draft(dir.path(), &edited).unwrap();
        assert_eq!(edited.revision, 2);
        let path = dir.path().join("theme-workshop/projects/ws-project.json");
        let before = std::fs::read(&path).unwrap();
        assert!(
            save_draft(dir.path(), &saved)
                .unwrap_err()
                .to_string()
                .contains("其他窗口")
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(
            !dir.path()
                .join("theme-workshop/active-project.json")
                .exists()
        );
        assert!(
            !dir.path()
                .join("theme-workshop/projects/ws-project.applied.json")
                .exists()
        );
        let mut invalid = edited;
        invalid.name.clear();
        assert!(save_draft(dir.path(), &invalid).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
