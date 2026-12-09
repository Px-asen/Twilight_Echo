use super::*;
use twilight_ui::workspaces::appearance_workspace::workshop_context_data as data;

pub(super) fn color_picker(
    queue: SharedEventQueue,
    project: String,
) -> std::rc::Rc<dyn Fn(ThemeTone, String, String, &mut Window, &mut App)> {
    std::rc::Rc::new(move |tone, key, previous, w, cx| {
        #[cfg(windows)]
        if let Some(owner) = twilight_windows::common::extract_win32_hwnd(w) {
            let raw = owner.0 as isize;
            let q = queue.clone();
            let id = project.clone();
            let seed = previous.clone();
            let locale = twilight_win32::locale::active_locale();
            cx.spawn(async move |cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        twilight_windows::common::choose_rgb_color_for_locale(raw, &seed, locale)
                    })
                    .await;
                push_event(
                    &q,
                    AppEvent::AppearanceDomainEvent(Event::WorkshopColorPicked(
                        id, tone, key, previous, result,
                    )),
                );
            })
            .detach();
        }
    })
}

impl TwilightDesktopApp {
    pub(super) fn accept_workshop_color(
        &mut self,
        project: &str,
        tone: ThemeTone,
        key: &str,
        previous: &str,
        result: Result<Option<String>, String>,
        cx: &mut Context<Self>,
    ) {
        if !self
            .shared
            .lock()
            .is_ok_and(|g| g.appearance_workspace.workshop.project.id == project)
        {
            return;
        }
        match result {
            Ok(Some(hex)) => {
                if let Some(value) = data::replace_color_rgb(previous, &hex) {
                    let event = if let Some(gradient) = key.strip_prefix("gradient:") {
                        let Some((index, token)) = gradient
                            .split_once(':')
                            .and_then(|(i, t)| i.parse::<usize>().ok().map(|i| (i, t)))
                        else {
                            return;
                        };
                        let Some(definition) = twilight_theme::get_theme_token_definition(token)
                        else {
                            return;
                        };
                        let Ok(g) = self.shared.lock() else {
                            return;
                        };
                        let original = data::token_value(
                            &g.appearance_workspace.workshop.project,
                            definition,
                            tone,
                        );
                        drop(g);
                        Event::SetToken(tone,token.into(),twilight_ui::workspaces::appearance_workspace::workshop_parameter_data::replace_gradient_color(&original,index,&value))
                    } else if let Some(token) = key.strip_prefix("token:") {
                        Event::SetToken(tone, token.into(), value)
                    } else if let Some(control) = key.strip_prefix("control:") {
                        Event::WorkshopSetValue(tone, control.into(), value)
                    } else {
                        return;
                    };
                    self.handle_appearance_domain_event(event, cx);
                }
            }
            Err(error) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.source_error = format!("选择颜色失败：{error}");
                }
            }
            _ => (),
        }
    }

    pub(super) fn accept_workshop_bound_asset(
        &mut self,
        project: &str,
        tone: ThemeTone,
        key: &str,
        result: Result<WorkshopAsset, String>,
        cx: &mut Context<Self>,
    ) {
        if !self
            .shared
            .lock()
            .is_ok_and(|g| g.appearance_workspace.workshop.project.id == project)
        {
            return;
        }
        match result {
            Ok(asset) => self.mutate_appearance_with_undo(cx, |m, _| {
                m.workshop
                    .project
                    .values
                    .for_tone_mut(tone)
                    .insert(key.into(), format!("url('{}')", asset.data_url));
                m.workshop
                    .project
                    .assets
                    .get_or_insert_with(Vec::new)
                    .push(asset);
                m.workshop.recompute_diagnostics();
                m.source_notice = "已导入并绑定背景图片".into();
            }),
            Err(error) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.appearance_workspace.source_error = format!("添加工坊素材失败: {error}");
                }
            }
        }
    }

    pub(super) fn pick_workshop_asset(
        &mut self,
        asset_type: ThemeAssetType,
        binding: Option<(ThemeTone, String)>,
        cx: &mut Context<Self>,
    ) {
        let project = self
            .shared
            .lock()
            .map(|g| g.appearance_workspace.workshop.project.id.clone())
            .unwrap_or_default();
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                if asset_type == ThemeAssetType::Font {
                    "导入工坊字体 (.woff2)"
                } else {
                    "导入工坊图片 (.png / .jpg / .webp)"
                }
                .into(),
            ),
        });
        let q = self.event_queue.clone();
        cx.spawn(async move |_, _| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.into_iter().next()
            {
                let result = std::fs::read(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| {
                        let ext = path
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        if !twilight_theme::is_valid_asset_magic_bytes(&bytes, &format!(".{ext}")) {
                            return Err("素材格式或魔数校验失败".into());
                        }
                        Ok(WorkshopAsset {
                            id: format!("asset-{}", uuid::Uuid::new_v4()),
                            name: path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("asset")
                                .into(),
                            r#type: asset_type,
                            data_url: format!(
                                "data:{};base64,{}",
                                mime_for_ext(&ext),
                                encode_base64(&bytes)
                            ),
                            license: "CC0 / Personal".into(),
                            source: "local-import".into(),
                            original_data_url: None,
                        })
                    });
                let event = if let Some((tone, key)) = binding {
                    Event::WorkshopBoundAssetPicked(project, tone, key, result)
                } else {
                    Event::WorkshopAssetPicked(result)
                };
                push_event(&q, AppEvent::AppearanceDomainEvent(event));
            }
        })
        .detach();
    }
}
