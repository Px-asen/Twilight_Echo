use super::*;
use twilight_theme::{ThemeEditorControlType, WorkshopProject, create_workshop_template};

fn live(app: &TwilightDesktopApp, request: &UiRequest) -> Result<(), String> {
    request.session.check_open()?;
    if let Some(owner) = &request.session.html_owner {
        return if twilight_shell::html_experience::mounted().iter().any(|m| m.id == owner.mount_id && !m.exited.get()) {
            Ok(())
        } else { Err("体验会话已关闭".into()) };
    }
    if app.rhine.active && Arc::ptr_eq(&app.rhine.services, &request.session) {
        Ok(())
    } else {
        Err("体验会话已关闭".into())
    }
}
fn project(rt: &TwilightRuntime, args: &Value) -> Result<WorkshopProject, String> {
    let id = text(args, "id", 4096)?;
    super::super::appearance_controller::load_workshop_projects(&rt.app().paths().data_dir)
        .0
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "主题项目已移除".into())
}
fn revision(p: &WorkshopProject, args: &Value) -> Result<(), String> {
    if args["revision"].as_u64() == Some(p.revision) {
        Ok(())
    } else {
        Err("主题已在其他页面更改，请重新打开后编辑".into())
    }
}
fn save(rt: &TwilightRuntime, p: &mut WorkshopProject) -> Result<(), String> {
    p.revision = p.revision.checked_add(1).ok_or("主题修订版本超出范围")?;
    p.updated_at = chrono::Utc::now().to_rfc3339();
    super::super::appearance_controller::save_workshop_project(&rt.app().paths().data_dir, p)
        .map_err(err)
}

pub(crate) fn handle_ui(
    app: &mut TwilightDesktopApp,
    request: UiRequest,
    window: &mut Window,
    cx: &mut Context<TwilightDesktopApp>,
) {
    if let Err(e) = live(app, &request) {
        request.finish(Err(e));
        return;
    }
    let Some(rt) = app.runtime.clone() else {
        request.finish(Err("应用服务尚未就绪".into()));
        return;
    };
    if matches!(
        request.method.as_str(),
        "themes.import" | "themes.export" | "dsp.import" | "dsp.export" | "diagnostics.export" | "files.export"
    ) {
        file_operation(app, request, rt, cx);
        return;
    }
    if matches!(
        request.method.as_str(),
        "plugins.install" | "plugins.update"
    ) {
        install_plugin(app, request, rt, window, cx);
        return;
    }
    let result = (|| -> Result<Value, String> {
        match request.method.as_str() {
            "themes.list" => {
                let mut projects = super::super::appearance_controller::load_workshop_projects(
                    &rt.app().paths().data_dir,
                )
                .0;
                projects.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                let descriptions = [
                    "从配色、圆角和干净的留白开始",
                    "选择一张壁纸，搭配清晰的半透明界面",
                    "为首页、列表和空状态安排自己的插画",
                    "半透明面板与柔和的层次，适合壁纸主题",
                    "清晰的文字和控件，兼顾深浅色可读性",
                    "紧凑列表与简洁播放栏，适合大曲库",
                ];
                let templates = twilight_theme::workshop::WORKSHOP_TEMPLATE_IDS
                    .iter()
                    .zip(descriptions)
                    .map(|(id, description)| {
                        create_workshop_template("template", id)
                            .map(|p| json!({"id":id,"name":p.name,"description":description}))
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(err)?;
                Ok(
                    json!({"enabled":true,"projects":projects.iter().map(|p|json!({"id":p.id,"name":p.name,"author":p.author,"version":p.version,"revision":p.revision,"updatedAt":p.updated_at,"lastApplied":p.last_applied})).collect::<Vec<_>>(),"templates":templates}),
                )
            }
            "themes.create" => {
                let mut p = create_workshop_template(
                    format!("ws-{}", uuid::Uuid::new_v4()),
                    text(&request.args, "template", 100)?,
                )
                .map_err(err)?;
                save(&rt, &mut p)?;
                app.hydrate_appearance_from_runtime(cx);
                Ok(Value::Null)
            }
            "themes.read" => {
                let p = project(&rt, &request.args)?;
                let controls = p
                    .active_editor()
                    .map(|e| {
                        e.controls
                            .iter()
                            .filter(|c| c.r#type != ThemeEditorControlType::Image)
                            .cloned()
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                Ok(
                    json!({"id":p.id,"revision":p.revision,"name":p.name,"controls":controls,"values":p.values}),
                )
            }
            "themes.edit" => {
                let mut p = project(&rt, &request.args)?;
                revision(&p, &request.args)?;
                let tone = match request.args["tone"].as_str() {
                    Some("dark") => ThemeTone::Dark,
                    Some("pureWhite") => ThemeTone::PureWhite,
                    _ => return Err("无效的主题模式".into()),
                };
                let id = text(&request.args, "control", 4096)?;
                let control = p
                    .active_editor()
                    .and_then(|e| e.controls.iter().find(|c| c.id == id))
                    .cloned()
                    .ok_or("该控件不能在这里修改")?;
                if control.r#type == ThemeEditorControlType::Image {
                    return Err("图像请在主题工坊中修改".into());
                }
                let val = text(&request.args, "value", 2048)?;
                if control.r#type == ThemeEditorControlType::Number {
                    let raw = val.replacen(control.unit.as_deref().unwrap_or(""), "", 1);
                    let n = raw.trim().parse::<f64>().map_err(|_| "数值超出范围")?;
                    if !n.is_finite()
                        || control.min.is_some_and(|m| n < m)
                        || control.max.is_some_and(|m| n > m)
                    {
                        return Err("数值超出范围".into());
                    }
                }
                if control.r#type == ThemeEditorControlType::Select
                    && control
                        .options
                        .as_ref()
                        .is_none_or(|opts| !opts.iter().any(|v| v == val))
                {
                    return Err("无效的选项".into());
                }
                p.values.for_tone_mut(tone).insert(id.into(), val.into());
                save(&rt, &mut p)?;
                app.hydrate_appearance_from_runtime(cx);
                Ok(json!({"revision":p.revision}))
            }
            "themes.apply" => {
                let mut p = project(&rt, &request.args)?;
                revision(&p, &request.args)?;
                twilight_theme::compile_workshop_theme(&p).map_err(err)?;
                p.last_applied = Some(twilight_theme::workshop::WorkshopLastApplied {
                    version: p.version.clone(),
                    at: chrono::Utc::now().to_rfc3339(),
                    revision: Some(p.revision),
                });
                save(&rt, &mut p)?;
                super::super::appearance_controller::save_applied_workshop_snapshot(
                    &rt.app().paths().data_dir,
                    &p,
                )
                .map_err(err)?;
                app.hydrate_appearance_from_runtime(cx);
                app.sync_shell_chrome(cx);
                Ok(Value::Null)
            }
            "host.fullscreen" => {
                window.toggle_fullscreen();
                Ok(Value::Null)
            }
            "host.panel" => {
                let panel = super::super::rhine_console::Panel::parse(text(&request.args, "name", 100)?)
                    .ok_or("未知的宿主面板")?;
                let manage_plugins = request.session.html_owner.as_ref().map_or(app.rhine.manage_plugins, |o| o.permissions.iter().any(|p| p == "plugins:manage"));
                if panel == super::super::rhine_console::Panel::Plugins && !manage_plugins {
                    return Err("该体验没有管理扩展的权限".into());
                }
                let placement=request.session.html_owner.as_ref().and_then(|o|twilight_shell::html_experience::mounted().into_iter().find(|m|m.id==o.mount_id)).map(|m|m.placement);
                match placement {
                    Some(twilight_shell::html_experience::Placement::Sidebar)=>return Err("请从主界面打开宿主设置面板。".into()),
                    Some(twilight_shell::html_experience::Placement::Panel)=>{app.close_experience_flyout(cx);app.set_active_tool(Some(panel.tool()),cx);},
                    _=>app.open_rhine_console(Some(panel), cx),
                }
                Ok(Value::Null)
            }
            "window.mini" | "window.lyrics" | "window.tray" => {
                let night = app.rhine.view.as_ref().is_some_and(|v| {
                    v.read(cx).preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night
                });
                let theme = if request.session.html_owner.is_some() {
                    twilight_windows::common::ExperienceWindowTheme::default()
                } else if night {
                    twilight_windows::common::ExperienceWindowTheme::RhineNight
                } else {
                    twilight_windows::common::ExperienceWindowTheme::Rhine
                };
                match request.method.as_str() {
                    "window.mini" => {
                        app.open_or_focus_mini_player(cx);
                        let h = app.mini_player_win.ok_or("迷你播放器未能打开")?;
                        h.update(cx, |v, _, cx| {
                            v.experience_theme = theme;
                            cx.notify()
                        })
                        .map_err(err)?;
                    }
                    "window.lyrics" => {
                        crate::desktop_lyrics_preferences::patch(rt.app(), json!({"enabled":true}))
                            .map_err(err)?;
                        app.open_or_focus_desktop_lyrics(cx);
                        let h = app.desktop_lyrics_win.ok_or("桌面歌词未能打开")?;
                        h.update(cx, |v, _, cx| {
                            v.experience_theme = theme;
                            cx.notify()
                        })
                        .map_err(err)?;
                    }
                    _ => {
                        let context = cx
                            .try_global::<crate::desktop_session::SessionContext>()
                            .cloned()
                            .ok_or("桌面会话不可用")?;
                        let (tx, rx) = tokio::sync::oneshot::channel();
                        context.send(crate::desktop_session::SessionCommand::ShowExperienceTray {
                            theme,
                            reply: Arc::new(std::sync::Mutex::new(Some(tx))),
                        });
                        let reply = request.clone();
                        cx.spawn(async move |_, _| {
                            reply.finish(
                                rx.await
                                    .map_err(|_| "托盘会话已关闭".to_string())
                                    .and_then(|r| r)
                                    .map(|_| Value::Null),
                            );
                        })
                        .detach();
                        return Ok(json!({"deferred":true}));
                    }
                }
                Ok(Value::Null)
            }
            _ => Err("未知主线程服务".into()),
        }
    })();
    if !matches!(&result,Ok(v) if v["deferred"]==true) {
        request.finish(result);
    }
    cx.notify();
}

fn file_operation(
    _app: &mut TwilightDesktopApp,
    request: UiRequest,
    rt: Arc<TwilightRuntime>,
    cx: &mut Context<TwilightDesktopApp>,
) {
    let import = request.method.ends_with(".import");
    let root = rt.app().paths().data_dir.clone();
    if request.method == "files.export" {
        let input = (|| {
            let name = text(&request.args, "name", 180)?;
            let content = text(&request.args, "content", 5 * 1024 * 1024)?;
            if name.is_empty() || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control) {
                return Err("无效的导出文件名".to_owned());
            }
            Ok((name.to_owned(), content.to_owned()))
        })();
        let (name, content) = match input { Ok(v) => v, Err(e) => { request.finish(Err(e)); return; } };
        let picker = cx.prompt_for_new_path(&root, Some(&name));
        cx.spawn(async move |weak, cx| {
            let result = async {
                let chosen = picker.await.map_err(err)?.map_err(err)?;
                weak.update(cx, |app, _| live(app, &request)).map_err(err)??;
                let Some(path) = chosen else { return Ok(json!({"saved":false})); };
                cx.background_executor().spawn(async move { std::fs::write(path, content) }).await.map_err(err)?;
                Ok(json!({"saved":true}))
            }.await;
            request.finish(result);
        }).detach();
        return;
    }
    if request.method == "diagnostics.export" {
        let name = format!(
            "TwilightEcho-diagnostics-{}.zip",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let picker = cx.prompt_for_new_path(&root, Some(&name));
        cx.spawn(async move |weak, cx| {
            let result = async {
                let chosen = picker.await.map_err(err)?.map_err(err)?;
                weak.update(cx, |app, _| live(app, &request))
                    .map_err(err)??;
                let Some(path) = chosen else {
                    return Ok(json!({"saved":false}));
                };
                let task = cx.update(|cx| {
                    gpui_tokio::Tokio::spawn(
                        cx,
                        twilight_core::diagnostics_bundle::export(rt, path),
                    )
                });
                task.await.map_err(err)?.map_err(err)?;
                Ok(json!({"saved":true}))
            }
            .await;
            request.finish(result);
        })
        .detach();
        return;
    }
    if request.method == "themes.export" {
        let valid = (|| {
            let p = project(&rt, &request.args)?;
            revision(&p, &request.args)?;
            if !matches!(request.args["format"].as_str(), Some("tep" | "project")) {
                return Err("无效的导出格式".into());
            }
            Ok(())
        })();
        if let Err(e) = valid {
            request.finish(Err(e));
            return;
        }
    }
    if import {
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                if request.method == "themes.import" {
                    "导入主题工坊项目 (.teworkshop)"
                } else {
                    "导入 DSP 场景包 (.tedsp)"
                }
                .into(),
            ),
        });
        cx.spawn(async move |weak, cx| {
            let chosen = picker
                .await
                .map_err(err)
                .and_then(|v| v.map_err(err))
                .map(|v| v.and_then(|p| p.into_iter().next()));
            let result = weak
                .update(cx, |app, cx| {
                    live(app, &request)?;
                    let Some(path) = chosen? else {
                        return Ok(if request.method == "themes.import" {
                            json!({"imported":false})
                        } else {
                            Value::Null
                        });
                    };
                    let bytes = std::fs::read(path).map_err(err)?;
                    if request.method == "themes.import" {
                        let mut p = twilight_theme::parse_teworkshop_bytes(&bytes).map_err(err)?;
                        p.id = format!("ws-{}", uuid::Uuid::new_v4());
                        p.revision = 0;
                        p.last_applied = None;
                        save(&rt, &mut p)?;
                        app.hydrate_appearance_from_runtime(cx);
                        Ok(json!({"imported":true}))
                    } else {
                        let outcome = rt.app().playback().import_tedsp(&bytes).map_err(err)?;
                        let current = rt
                            .app()
                            .playback()
                            .native()
                            .and_then(|n| n.dsp.rack_state().scene_id);
                        super::super::dsp_workspace_controller::apply_tedsp_import_to_runtime(
                            rt.app(),
                            &outcome,
                            current.as_deref(),
                        )?;
                        app.reload_rack(cx);
                        Ok(Value::Null)
                    }
                })
                .map_err(err)
                .and_then(|r| r);
            request.finish(result);
        })
        .detach();
    } else {
        let name = match request.method.as_str() {
            "themes.export" => {
                if request.args["format"] == "tep" {
                    "TwilightEcho-theme.tep"
                } else {
                    "TwilightEcho-theme.teworkshop"
                }
            }
            "dsp.export" => "Rhine-Music.tedsp",
            _ => unreachable!("diagnostics export is handled asynchronously"),
        };
        let picker = cx.prompt_for_new_path(&root, Some(name));
        cx.spawn(async move |weak, cx| {
            let chosen = picker.await.map_err(err).and_then(|v| v.map_err(err));
            let result = weak
                .update(cx, |app, _| {
                    live(app, &request)?;
                    let Some(path) = chosen? else {
                        return Ok(if request.method == "dsp.export" {
                            Value::Null
                        } else {
                            json!({"saved":false})
                        });
                    };
                    match request.method.as_str() {
                        "themes.export" => {
                            let p = project(&rt, &request.args)?;
                            revision(&p, &request.args)?;
                            let bytes = if request.args["format"] == "tep" {
                                twilight_theme::write_workshop_tep_archive(&p).map_err(err)?
                            } else {
                                serde_json::to_vec_pretty(&p).map_err(err)?
                            };
                            std::fs::write(path, bytes).map_err(err)?;
                            Ok(json!({"saved":true}))
                        }
                        "dsp.export" => {
                            let bytes = rt
                                .app()
                                .playback()
                                .export_tedsp(
                                    optional_text(&request.args, "name", "Rhine Music", 4096)?,
                                    &rt.app().settings().snapshot(),
                                )
                                .map_err(err)?;
                            std::fs::write(path, bytes).map_err(err)?;
                            Ok(Value::Null)
                        }
                        _ => unreachable!("unknown file export"),
                    }
                })
                .map_err(err)
                .and_then(|r| r);
            request.finish(result);
        })
        .detach();
    }
}

fn install_plugin(
    _app: &mut TwilightDesktopApp,
    request: UiRequest,
    rt: Arc<TwilightRuntime>,
    window: &mut Window,
    cx: &mut Context<TwilightDesktopApp>,
) {
    let handle = window.window_handle();
    let picker = (request.method == "plugins.install").then(|| {
        cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 Twilight Echo 扩展包 (.tep)".into()),
        })
    });
    cx.spawn(async move |weak, cx| {
        let result = async {
            let path = if let Some(picker) = picker {
                match picker
                    .await
                    .map_err(err)?
                    .map_err(err)?
                    .and_then(|p| p.into_iter().next())
                {
                    Some(p) => Some(p),
                    None => return Ok(Value::Null),
                }
            } else {
                None
            };
            weak.update(cx, |app, _| live(app, &request))
                .map_err(err)??;
            let runtime = rt.clone();
            let id = request.args["id"].as_str().unwrap_or("").to_owned();
            let task = cx.update(|cx| {
                gpui_tokio::Tokio::spawn(cx, async move {
                    if let Some(path) = path {
                        runtime.preview_tep_install(&path).await.map_err(err)
                    } else {
                        runtime.preview_market_install(&id).await.map_err(err)
                    }
                })
            });
            let preview = task.await.map_err(err)??;
            weak.update(cx, |app, _| live(app, &request))
                .map_err(err)??;
            if preview.built_in_blocked {
                return Err("系统内置扩展不能被覆盖安装".into());
            }
            let detail = format!(
                "{} v{}\n{}\n\n权限：{}\n签名：{}\n{}",
                preview.name,
                preview.version,
                preview.description,
                preview.permissions.join("、"),
                preview.signature_status,
                preview.risk_warnings.join("\n")
            );
            let prompt = handle
                .update(cx, |_, window, cx| {
                    window.prompt(
                        gpui::PromptLevel::Warning,
                        "确认安装扩展",
                        Some(&detail),
                        &[
                            gpui::PromptButton::Cancel("取消".into()),
                            gpui::PromptButton::Ok("安装并启用".into()),
                        ],
                        cx,
                    )
                })
                .map_err(err)?;
            if prompt.await != Ok(1) {
                if preview.source_kind == "market"
                    && let Some(path) = preview.staged_path
                {
                    std::fs::remove_file(path).map_err(err)?;
                }
                return Ok(Value::Null);
            }
            weak.update(cx, |app, _| live(app, &request))
                .map_err(err)??;
            let task = cx.update(|cx| {
                gpui_tokio::Tokio::spawn(cx, async move {
                    if preview.source_kind == "market" {
                        rt.install_from_market_confirmed(&preview, true)
                            .await
                            .map_err(err)
                    } else {
                        rt.install_previewed_tep(&preview, true).await.map_err(err)
                    }
                })
            });
            task.await.map_err(err)??;
            Ok(Value::Null)
        }
        .await;
        request.finish(result);
    })
    .detach();
}
