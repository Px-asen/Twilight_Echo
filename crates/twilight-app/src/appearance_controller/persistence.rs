//! Publish the candidate files only when activation succeeds; retain the old profile on failure.
use super::*;
use std::io::{Read, Write};

/// Apply must not publish a profile if a bound file disappeared after the preview
/// loaded it. Unbound archive entries are not needed to use the current profile.
pub(super) fn check_bound_assets(data: &Path, profile: &ThemeProfileV2) -> anyhow::Result<()> {
    let mut ids = std::collections::BTreeSet::new();
    if let Some(b) = &profile.asset_bindings {
        ids.extend(
            [
                &b.app_background,
                &b.local_background,
                &b.settings_background,
                &b.streaming_background,
                &b.player_background,
                &b.sans_font,
                &b.display_font,
                &b.rounded_font,
            ]
            .into_iter()
            .filter_map(Option::as_deref),
        );
    }
    let root = data.join("theme-assets").join(sanitize_id(&profile.id));
    for id in ids {
        let asset = profile
            .assets
            .iter()
            .flatten()
            .find(|a| a.id == id)
            .ok_or_else(|| anyhow::anyhow!("主题绑定的本地资源不可用：{id}"))?;
        let relative = normalize_safe_asset_rel_path(&asset.path)
            .ok_or_else(|| anyhow::anyhow!("无效的主题资源路径：{}", asset.path))?;
        let path = root.join(relative);
        let file = std::fs::File::open(&path)
            .map_err(|e| anyhow::anyhow!("无法读取绑定的主题资源 {}：{e}", asset.path))?;
        let info = file.metadata()?;
        anyhow::ensure!(
            info.is_file() && info.len() <= twilight_theme::archive::MAX_THEME_ARCHIVE_BYTES as u64,
            "主题资源文件无效：{}",
            asset.path
        );
        // All the supported formats are identified within the first twelve bytes.
        let mut header = Vec::with_capacity(12);
        file.take(12).read_to_end(&mut header)?;
        anyhow::ensure!(
            twilight_theme::assets::is_valid_asset_magic_bytes(
                &header,
                &twilight_theme::assets::lowercase_extension(relative)
            ),
            "主题资源格式无效：{}",
            asset.path
        );
    }
    Ok(())
}

pub(super) fn persist_candidate(
    data: &Path,
    library: &ThemeLibraryDocument,
    project: Option<&WorkshopProject>,
    activate: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut paths = vec![data.join("theme-library.json")];
    if let Some(project) = project {
        compile_workshop_theme(project)?;
        let folder = data.join("theme-workshop");
        let id = sanitize_id(&project.id);
        paths.extend([
            folder.join("projects").join(format!("{id}.json")),
            folder.join("projects").join(format!("{id}.applied.json")),
            folder.join("active-project.json"),
        ]);
    }
    let paths = paths.into_iter().flat_map(|p| {
        let backup = twilight_core::twilight_media::atomic_json::backup_path_for(&p);
        [p, backup]
    });
    let mut prior = Vec::new();
    for path in paths {
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        prior.push((path, bytes));
    }
    let result = (|| {
        save_theme_library(data, library)?;
        if let Some(project) = project {
            save_workshop_project(data, project)?;
            save_applied_workshop_snapshot(data, project)?;
        }
        activate()
    })();
    if let Err(error) = result {
        let mut recovery_errors = Vec::new();
        for (path, bytes) in prior {
            let restored = (|| -> anyhow::Result<()> {
                if let Some(bytes) = bytes {
                    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
                    file.write_all(&bytes)?;
                    file.as_file().sync_all()?;
                    file.persist(&path).map_err(|e| e.error)?;
                } else if let Err(error) = std::fs::remove_file(&path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    return Err(error.into());
                }
                Ok(())
            })();
            if let Err(error) = restored {
                recovery_errors.push(error.to_string());
            }
        }
        if !recovery_errors.is_empty() {
            anyhow::bail!(
                "{error}; 恢复之前的主题文件失败：{}",
                recovery_errors.join("; ")
            );
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_assets_require_readable_profile_owned_content_and_unbound_assets_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let mut profile = get_built_in_theme_preset("builtin:twilight-echo-default")
            .unwrap()
            .clone();
        profile.id = "asset-check".into();
        profile.assets = Some(vec![ThemeAssetReference {
            id: "icon".into(),
            path: "icons/home.png".into(),
            r#type: ThemeAssetType::Image,
        }]);
        assert!(check_bound_assets(dir.path(), &profile).is_ok());
        profile
            .icon_bindings
            .get_or_insert_with(Default::default)
            .insert(ThemeIconSlot::NavigationHome, "icon".into());
        // As in Electron's ThemeService, optional icon overrides can fall back to their glyph.
        assert!(check_bound_assets(dir.path(), &profile).is_ok());
        profile
            .asset_bindings
            .get_or_insert_with(Default::default)
            .app_background = Some("icon".into());
        assert!(
            check_bound_assets(dir.path(), &profile)
                .unwrap_err()
                .to_string()
                .contains("home.png")
        );
        let icons = dir.path().join("theme-assets/asset-check/icons");
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(icons.join("home.png"), b"missing").unwrap();
        assert!(
            check_bound_assets(dir.path(), &profile)
                .unwrap_err()
                .to_string()
                .contains("格式")
        );
        std::fs::write(icons.join("home.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        assert!(check_bound_assets(dir.path(), &profile).is_ok());
        profile
            .asset_bindings
            .get_or_insert_with(Default::default)
            .app_background = Some("lost-background".into());
        assert!(
            check_bound_assets(dir.path(), &profile)
                .unwrap_err()
                .to_string()
                .contains("lost-background")
        );
    }

    #[test]
    fn failed_activation_restores_library_and_workshop_without_publishing_candidate() {
        let dir = tempfile::tempdir().unwrap();
        let mut old = ThemeLibraryDocument::default();
        old.profiles.push(
            get_built_in_theme_preset("builtin:twilight-echo-default")
                .unwrap()
                .clone(),
        );
        save_theme_library(dir.path(), &old).unwrap();
        let before = std::fs::read(dir.path().join("theme-library.json")).unwrap();
        let mut candidate = old.clone();
        candidate.profiles[0].name = "Unsaved candidate".into();
        let project = WorkshopProject::new("transaction-project", "Candidate", None);
        let result = persist_candidate(dir.path(), &candidate, Some(&project), || {
            anyhow::bail!("activation refused")
        });
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("activation refused")
        );
        assert_eq!(
            std::fs::read(dir.path().join("theme-library.json")).unwrap(),
            before
        );
        assert!(
            !dir.path()
                .join("theme-workshop/active-project.json")
                .exists()
        );
        assert!(
            !dir.path()
                .join("theme-workshop/projects/transaction-project.applied.json")
                .exists()
        );
        assert!(
            !dir.path()
                .join("theme-workshop/projects/transaction-project.json")
                .exists()
        );
    }

    #[test]
    fn save_failure_never_calls_activation() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("theme-library.json")).unwrap();
        let invoked = std::cell::Cell::new(false);
        assert!(
            persist_candidate(dir.path(), &ThemeLibraryDocument::default(), None, || {
                invoked.set(true);
                Ok(())
            })
            .is_err()
        );
        assert!(!invoked.get());
    }
}
