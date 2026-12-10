//! Capture the currently edited appearance as a portable Workshop project.
//! Shared by the unified .TEP export and transfer to advanced tools.
use super::*;
use serde_json::Value;
use twilight_theme::{
    StructuredPluginTheme, StructuredPluginVariant, StructuredPluginVariants,
    app_font_css_variables, app_font_rendering_css_variables, resolve_theme_profile_modes,
    resolve_theme_profile_window_defaults,
};

impl TwilightDesktopApp {
    pub(super) fn capture_appearance_project(&self, cx: &App) -> anyhow::Result<WorkshopProject> {
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("主题存储尚未就绪"))?;
        let shared = self
            .shared
            .lock()
            .map_err(|_| anyhow::anyhow!("主题草稿不可用"))?;
        let bar = shared.draft_bar.read(cx);
        capture_from_runtime(&shared.appearance_workspace, &bar.base, &bar.value, runtime)
    }

    pub(super) fn export_current_appearance(&mut self, cx: &mut Context<Self>) {
        if self.block_workshop_candidate_finish(cx) {
            return;
        }
        if self.in_advanced_workshop() && !self.persist_workshop_draft(cx) {
            return;
        }
        let prepared = self.capture_appearance_project(cx).and_then(|project| {
            let bytes = write_workshop_tep_archive(&project)?;
            Ok((project.name, bytes))
        });
        let (name, bytes) = match prepared {
            Ok(value) => value,
            Err(error) => {
                self.handle_appearance_domain_event(
                    Event::ExportFinished(Err(error.to_string())),
                    cx,
                );
                return;
            }
        };
        self.prompt_appearance_export(&name, "tep", bytes, cx);
    }

    pub(super) fn transfer_appearance_to_advanced(&mut self, cx: &mut Context<Self>) {
        let prepared = self.capture_appearance_project(cx).and_then(|project| {
            let runtime = self
                .runtime
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("主题存储尚未就绪"))?;
            workshop_store::save_draft(&runtime.app().paths().data_dir, &project)
        });
        match prepared {
            Ok(project) => {
                self.adopt_workshop_project(project, cx);
                if let Ok(mut shared) = self.shared.lock() {
                    let m = &mut shared.appearance_workspace;
                    m.workshop.mode = WorkshopMode::Professional;
                    m.workshop_tool = Some(WorkshopTool::Project);
                    m.source_notice = "当前草稿已转入高级工具".into();
                }
            }
            Err(error) => {
                if let Ok(mut shared) = self.shared.lock() {
                    shared.appearance_workspace.source_error = format!("转入高级工具失败：{error}");
                }
                cx.notify();
            }
        }
    }
}

pub(super) fn capture(
    model: &AppearanceWorkspaceModel,
    id: &str,
    accents: Option<[&str; 2]>,
    mut read_asset: impl FnMut(&str) -> anyhow::Result<String>,
) -> anyhow::Result<WorkshopProject> {
    if model.active_tab == AppearanceWorkspaceTab::Workshop
        || model.selected_preset_id.starts_with("workshop:")
    {
        let mut project = serde_json::to_value(&model.workshop.project)?;
        portable(&mut project, &mut read_asset)?;
        return Ok(serde_json::from_value(project)?);
    }
    let profile = build_editable_profile_from_model(
        model,
        model.selected_profile.as_ref().map(|p| p.id.as_str()),
        None,
    );
    let mut project = WorkshopProject::new(id, &profile.name, None);
    project.updated_at = chrono::Utc::now().to_rfc3339();
    project.description = profile.description.clone();
    let mut appearance = model.draft.clone();
    appearance.appearance_layers = Some(model.layers.clone());
    appearance.card_appearance = model.card_appearance.clone();
    appearance.surface_material = model.surface_material;
    let mut appearance = serde_json::to_value(appearance)?;
    portable(&mut appearance, &mut read_asset)?;
    let appearance: AppearanceDraft = serde_json::from_value(appearance)?;

    let mut fonts = app_font_css_variables(Some(&model.font_family));
    fonts.extend(app_font_rendering_css_variables(model.font_rendering));
    let variant = |tone| {
        let mut tokens = resolve_theme_profile_tokens(Some(&profile), tone);
        if let Some(accents) = accents {
            let color = twilight_theme::resolve_app_accent_color(
                accents[usize::from(tone == ThemeTone::Dark)],
            );
            let background = tokens
                .get("surface.app")
                .map(String::as_str)
                .unwrap_or(tone.default_canvas());
            tokens.extend(twilight_theme::create_theme_accent_token_overrides(
                &color, tone, background, false,
            ));
            tokens.extend(profile.overrides.for_tone(tone).clone());
        }
        for definition in twilight_theme::THEME_TOKEN_DEFINITIONS.iter() {
            if !profile.overrides.for_tone(tone).contains_key(definition.id)
                && let Some(value) = fonts.get(definition.css_variable)
            {
                tokens.insert(definition.id.to_string(), value.clone());
            }
        }
        Some(StructuredPluginVariant { tokens })
    };
    project.base.variables.extend(fonts.clone());

    let mut assets = HashMap::<String, String>::new();
    let mut data = |asset_id: &str| -> anyhow::Result<String> {
        if let Some(value) = assets.get(asset_id) {
            return Ok(value.clone());
        }
        let asset = profile
            .assets
            .as_deref()
            .unwrap_or_default()
            .iter()
            .find(|a| a.id == asset_id)
            .ok_or_else(|| anyhow::anyhow!("主题绑定的素材不存在：{asset_id}"))?;
        let source = format!(
            "theme-asset://asset/{}/{}",
            twilight_theme::assets::encode_uri_component(&profile.id),
            asset.path
        );
        let value = read_asset(&source)?;
        assets.insert(asset_id.to_string(), value.clone());
        Ok(value)
    };
    let mut icons = profile.icon_bindings.clone().unwrap_or_default();
    icons.clear();
    for (slot, asset) in profile.icon_bindings.as_ref().into_iter().flatten() {
        icons.insert(*slot, data(asset)?);
    }
    if let Some(bindings) = &profile.asset_bindings {
        let backgrounds = [
            (&bindings.app_background, "--te-app-bg-image"),
            (&bindings.local_background, "--te-local-bg-image"),
            (&bindings.settings_background, "--te-settings-bg-image"),
            (&bindings.streaming_background, "--te-streaming-bg-image"),
            (&bindings.player_background, "--te-player-bg-image"),
        ];
        for (asset, variable) in backgrounds {
            if let Some(asset) = asset {
                project
                    .base
                    .variables
                    .insert(variable.into(), format!("url('{}')", data(asset)?));
            } else if variable != "--te-app-bg-image" && bindings.app_background.is_some() {
                project
                    .base
                    .variables
                    .insert(variable.into(), "var(--te-app-bg-image)".into());
            }
        }
        for (asset, family) in [
            (&bindings.sans_font, "sans"),
            (&bindings.display_font, "display"),
            (&bindings.rounded_font, "rounded"),
        ] {
            if let Some(asset) = asset {
                let family_name = format!("custom-{id}-{family}");
                project.base.css.push_str(&format!(
                    "\n@font-face{{font-family:'{family_name}';src:url('{}') format('woff2');font-display:swap;font-weight:100 900}}",
                    data(asset)?
                ));
                project.base.variables.insert(
                    format!("--te-font-{family}"),
                    format!("'{family_name}',sans-serif"),
                );
            }
        }
    }
    project.base.structured = Some(StructuredPluginTheme::V3 {
        variants: StructuredPluginVariants {
            pure_white: variant(ThemeTone::PureWhite),
            dark: variant(ThemeTone::Dark),
        },
        modes: Some(resolve_theme_profile_modes(Some(&profile))),
        window_defaults: Some(resolve_theme_profile_window_defaults(Some(&profile))),
        layout: None,
        appearance_layers: appearance.appearance_layers.clone(),
        appearance: Some(appearance),
        tone_schedule: profile.tone_schedule,
        icon_assets: (!icons.is_empty()).then_some(icons),
    });
    Ok(project)
}

pub(super) fn capture_from_runtime(
    model: &AppearanceWorkspaceModel,
    bar_base: &bar_preferences::EditorValue,
    bar_value: &bar_preferences::EditorValue,
    runtime: &TwilightRuntime,
) -> anyhow::Result<WorkshopProject> {
    let mut settings = runtime.app().settings().snapshot();
    bar_value.write(&mut settings, bar_base)?;
    let mut model = model.clone();
    model.draft.player_bar = settings.player_bar.clone();
    model.draft.navigation_pages = Some(serde_json::to_value(&settings.navigation_pages)?);
    if bar_base.materials != bar_value.materials {
        let layers = model
            .layers
            .scopes
            .entry(AppearanceLayerScope::PlayerBar)
            .or_default();
        layers.light.material = bar_value.materials[0].clone();
        layers.dark.material = bar_value.materials[1].clone();
    }
    let mut cache = HashMap::new();
    capture(
        &model,
        &uuid::Uuid::new_v4().to_string(),
        Some([&settings.light_accent_color, &settings.dark_accent_color]),
        |source| {
            if let Some(value) = cache.get(source) {
                return Ok(String::clone(value));
            }
            let value = read_runtime_asset(runtime, source)?;
            cache.insert(source.to_string(), value.clone());
            Ok(value)
        },
    )
}

fn read_runtime_asset(runtime: &TwilightRuntime, source: &str) -> anyhow::Result<String> {
    let path = if source.starts_with("background://") || source.starts_with("app-background://") {
        background_assets::pref_path(runtime, source)
            .ok_or_else(|| anyhow::anyhow!("主题背景文件不存在：{source}"))?
    } else if let Some(path) = source.strip_prefix("theme-asset://asset/") {
        let (id, relative) = path
            .split_once('/')
            .ok_or_else(|| anyhow::anyhow!("主题素材地址无效"))?;
        let id = decode_component(id)?;
        let relative = decode_component(relative)?;
        let relative = normalize_safe_asset_rel_path(&relative)
            .ok_or_else(|| anyhow::anyhow!("主题素材路径无效"))?;
        let root = runtime.app().paths().data_dir.join("theme-assets");
        let owned = root.canonicalize()?;
        [root.join(sanitize_id(&id)), root.join("_staging")]
            .into_iter()
            .flat_map(|base| [base.join(relative), base.join("assets").join(relative)])
            .filter_map(|path| path.canonicalize().ok())
            .find(|path| path.starts_with(&owned) && path.is_file())
            .ok_or_else(|| anyhow::anyhow!("主题素材文件不存在：{source}"))?
    } else {
        anyhow::bail!("不支持的主题素材地址：{source}")
    };
    let bytes = std::fs::read(&path)?;
    anyhow::ensure!(
        bytes.len() <= MAX_WORKSHOP_PROJECT_BYTES,
        "主题素材超过大小限制"
    );
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        _ => anyhow::bail!("不支持的主题素材格式：{extension}"),
    };
    anyhow::ensure!(
        twilight_theme::assets::is_valid_asset_magic_bytes(&bytes, &format!(".{extension}")),
        "主题素材格式与内容不匹配"
    );
    Ok(format!("data:{mime};base64,{}", encode_base64(&bytes)))
}

fn decode_component(source: &str) -> anyhow::Result<String> {
    let mut bytes = Vec::with_capacity(source.len());
    let mut input = source.bytes();
    while let Some(value) = input.next() {
        if value == b'%' {
            let high = input.next().and_then(|b| (b as char).to_digit(16));
            let low = input.next().and_then(|b| (b as char).to_digit(16));
            let (Some(high), Some(low)) = (high, low) else {
                anyhow::bail!("主题素材地址编码无效")
            };
            bytes.push((high * 16 + low) as u8);
        } else {
            bytes.push(value);
        }
    }
    Ok(String::from_utf8(bytes)?)
}

fn portable(
    value: &mut Value,
    read_asset: &mut impl FnMut(&str) -> anyhow::Result<String>,
) -> anyhow::Result<()> {
    match value {
        Value::String(source)
            if source.starts_with("background://")
                || source.starts_with("app-background://")
                || source.starts_with("theme-asset://") =>
        {
            *source = read_asset(source)?;
        }
        Value::Array(values) => {
            for value in values {
                portable(value, read_asset)?;
            }
        }
        Value::Object(values) => {
            for value in values.values_mut() {
                portable(value, read_asset)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workshop_snapshot_embeds_nested_images_and_preserves_original_draft() {
        let mut model = AppearanceWorkspaceModel::default();
        model.active_tab = AppearanceWorkspaceTab::Workshop;
        let mut layers = twilight_theme::default_appearance_layers();
        layers
            .scopes
            .entry(AppearanceLayerScope::InnerPanel)
            .or_default()
            .light
            .skin
            .image = "background://workshop.png".into();
        model.workshop.project.base.structured = Some(StructuredPluginTheme::V3 {
            variants: Default::default(),
            modes: None,
            window_defaults: None,
            layout: None,
            appearance_layers: Some(layers),
            appearance: None,
            tone_schedule: None,
            icon_assets: None,
        });
        let before = model.workshop.project.clone();
        const IMAGE: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jxfoAAAAASUVORK5CYII=";
        let project = capture(&model, "ignored", None, |source| {
            assert_eq!(source, "background://workshop.png");
            Ok(IMAGE.into())
        })
        .unwrap();
        assert_eq!(model.workshop.project, before);
        let serialized = serde_json::to_string(&project).unwrap();
        assert!(serialized.contains(IMAGE));
        assert!(!serialized.contains("background://"));
        assert!(capture(&model, "ignored", None, |_| anyhow::bail!("missing skin")).is_err());
    }

    #[test]
    fn tep_captures_both_unsaved_tones_and_modes_from_current_studio() {
        let mut model = AppearanceWorkspaceModel::default();
        apply_select_source(
            "preset:builtin:twilight-echo-default",
            &mut model,
            &DomainState::default(),
        );
        model.active_tab = AppearanceWorkspaceTab::Studio;
        model
            .studio_light_overrides
            .insert("color.primary.500".into(), "#a43e6d".into());
        model
            .studio_dark_overrides
            .insert("color.primary.500".into(), "#51c8b4".into());
        model
            .studio_modes
            .navigation
            .get_or_insert_with(Default::default)
            .style = Some(twilight_theme::ThemeNavigationStyle::Rail);
        let project = capture(&model, "00000000-0000-4000-8000-000000000001", None, |_| {
            anyhow::bail!("unexpected asset")
        })
        .unwrap();
        let bytes = write_workshop_tep_archive(&project).unwrap();
        let package = parse_tep_theme_package(&bytes).unwrap();
        let structured = package.themes[0].structured.as_ref().unwrap();
        assert_eq!(
            structured.variants().pure_white.as_ref().unwrap().tokens["color.primary.500"],
            "#a43e6d"
        );
        assert_eq!(
            structured.variants().dark.as_ref().unwrap().tokens["color.primary.500"],
            "#51c8b4"
        );
        assert_eq!(
            structured
                .modes()
                .unwrap()
                .navigation
                .as_ref()
                .unwrap()
                .style,
            Some(twilight_theme::ThemeNavigationStyle::Rail)
        );
        assert_eq!(
            model.selected_preset_id,
            "preset:builtin:twilight-echo-default"
        );
    }

    #[test]
    fn nested_portable_assets_fail_as_one_snapshot_when_a_file_is_missing() {
        let mut value = serde_json::json!({"scopes":{"inner-panel":{"skin":{"source":"background://cover.png"}}},"nested":["theme-asset://asset/user/one.png"]});
        let mut requests = Vec::new();
        let error = portable(&mut value, &mut |source| {
            requests.push(source.to_string());
            anyhow::bail!("source unavailable")
        })
        .unwrap_err();
        assert!(error.to_string().contains("source unavailable"));
        assert_eq!(requests.len(), 1);
    }

    #[test]
    fn repeated_icon_and_background_binding_share_one_portable_asset() {
        let mut model = AppearanceWorkspaceModel::default();
        apply_select_source(
            "preset:builtin:twilight-echo-default",
            &mut model,
            &DomainState::default(),
        );
        model.active_tab = AppearanceWorkspaceTab::Studio;
        let profile = model.selected_profile.as_mut().unwrap();
        profile.assets = Some(vec![ThemeAssetReference {
            id: "cover".into(),
            path: "images/cover.png".into(),
            r#type: ThemeAssetType::Image,
        }]);
        profile.asset_bindings = Some(twilight_theme::ThemeAssetBindings {
            app_background: Some("cover".into()),
            ..Default::default()
        });
        model
            .studio_icon_bindings
            .insert(ThemeIconSlot::NavigationHome, "cover".into());
        let mut requests = Vec::new();
        let project = capture(&model, "portable-bindings", None, |source| {
            requests.push(source.to_string());
            Ok("data:image/png;base64,aW1hZ2U=".into())
        })
        .unwrap();
        assert_eq!(requests.len(), 1);
        assert!(project.base.variables["--te-app-bg-image"].starts_with("url('data:"));
        assert_eq!(
            project.base.variables["--te-player-bg-image"],
            "var(--te-app-bg-image)"
        );
        assert!(
            serde_json::to_string(&project)
                .unwrap()
                .contains("data:image/png;base64,aW1hZ2U=")
        );
        assert!(
            !serde_json::to_string(&project)
                .unwrap()
                .contains("theme-asset://")
        );
    }
}
