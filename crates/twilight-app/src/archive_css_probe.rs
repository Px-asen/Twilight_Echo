//! Real UI trial lifecycle plus source-equivalent CSS injection on Aurora's production page.
use super::*;
use appearance_controller::Event;
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_theme::{ThemeTone, WorkshopProject, WorkshopSurface};
use twilight_ui::workspaces::appearance_workspace::{AppearancePartId, WorkshopPreviewState};

fn archive_text_audit_key(key: &str) -> bool {
    matches!(key, "archive-masthead-title-layout" | "archive-masthead-dot-layout" | "archive-eyebrow-copy-layout" | "archive-resume-title-layout")
        || key.starts_with("archive-album-title-")
}

async fn dispatch(h: H, value: AppEvent, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| push_event(&app.event_queue, value))?;
    frame(h, cx).await?;
    frame(h, cx).await
}
async fn event(h: H, value: Event, cx: &mut AsyncApp) -> anyhow::Result<()> {
    dispatch(h, AppEvent::AppearanceDomainEvent(value), cx).await
}
fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let prefix = format!("window:{:?}:", w.window_handle().window_id());
        let node_prefix = format!("archive-css-node-{:?}-", w.window_handle().window_id());
        cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>()
            .0
            .lock()
            .retain(|key, _| !key.starts_with(&prefix));
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .retain(|key, _| !key.starts_with("archive-") && !key.starts_with("arc-"));
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .values
            .retain(|key, _| !key.starts_with(&node_prefix) && !archive_text_audit_key(key));
        w.refresh();
        w.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    h.update(cx,|app,w,cx|{
        hidden(w)?;
        let prefix=format!("window:{:?}:",w.window_handle().window_id());
        let node_prefix=format!("archive-css-node-{:?}-",w.window_handle().window_id());
        let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let styles=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let theme=ActiveThemeState::for_window(w,cx).unwrap();
        let shared=app.shared.lock().unwrap();
        let state=json!({"name":name,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"windowId":format!("{:?}",w.window_handle().window_id()),
            "trial":shared.appearance_workspace.workshop_live_preview,"selection":theme.selection,"preset":app.local_pages.read(cx).model.preset_id,
            "globalWorkshop":ActiveThemeState::global(cx).workshop_runtime.is_some(),
            "windowWorkshop":theme.workshop_runtime.as_ref().map(|runtime|&runtime.project_id),
            "barMode":app.shell.read(cx).model.player_bar_mode,
            "tone":theme.tone,
            "barColors":audit.values.get("standard-bar-colors").and_then(|value|serde_json::from_str::<serde_json::Value>(value).ok()),
            "navigation":audit.values.get(&format!("archive-navigation-{:?}",w.window_handle().window_id())).and_then(|value|serde_json::from_str::<serde_json::Value>(value).ok()),
            "styles":styles.iter().filter_map(|(k,v)|k.strip_prefix(&prefix).map(|k|(k,json!({"properties":v.properties,"font":v.font_px,"unsupported":v.patch.unsupported_values})))).collect::<std::collections::BTreeMap<_,_>>(),
            "marks":audit.elements.iter().filter(|(k,_)|k.starts_with("archive-")||k.starts_with("arc-")).collect::<std::collections::BTreeMap<_,_>>(),
            "values":audit.values.iter().filter(|(k,_)|k.starts_with(&node_prefix)).collect::<std::collections::BTreeMap<_,_>>(),
            "textLayout":audit.values.iter().filter(|(k,_)|archive_text_audit_key(k))
                .filter_map(|(k,v)|serde_json::from_str::<serde_json::Value>(v).ok().map(|v|(k,json!({"lines":v["lines"],"lineHeight":v["lineHeight"],"width":v["width"],"tracking":v["tracking"]})))).collect::<std::collections::BTreeMap<_,_>>()});
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&state)?)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_,anyhow::Error>(state)
    })?
}
async fn align(h: H, id: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..4 {
        h.update(cx, |_, w, cx| {
            let delta = if let Some(id) = id {
                let bounds = cx
                    .global::<twilight_ui::audit::NativeUiAudit>()
                    .elements
                    .get(id)
                    .and_then(|v| v.first())
                    .ok_or_else(|| anyhow::anyhow!("Archive target absent: {id}"))?;
                80. - bounds[1]
            } else {
                100000.
            };
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(w.viewport_size().width / 2., px(350.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
        frame(h, cx).await?;
    }
    home_shortcuts_probe::move_to(h, None, cx)?;
    frame(h, cx).await
}
async fn run_case(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    item: &serde_json::Value,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    let name = item["name"].as_str().unwrap();
    let settings_before = serde_json::to_value(rt.app().settings().snapshot())?;
    h.update(cx, |app, _, cx| {
        app.set_active_tool(Some(TitleBarTool::Appearance), cx)
    })?;
    let tone = if item["tone"] == "dark" {
        ThemeTone::Dark
    } else {
        ThemeTone::PureWhite
    };
    event(h, Event::ToggleFullPreview(false), cx).await?;
    event(h, Event::WorkshopToggleLivePreview(false), cx).await?;
    home_shortcuts_probe::resize(h, 1264, 727, cx).await?;
    let project: WorkshopProject = serde_json::from_value(item["project"].clone())?;
    event(h, Event::WorkshopImported(Ok(project.clone())), cx).await?;
    dispatch(h, AppEvent::AppearanceTone(tone), cx).await?;
    event(
        h,
        Event::WorkshopSelectSurface(WorkshopSurface::LocalHome),
        cx,
    )
    .await?;
    event(
        h,
        Event::WorkshopPreviewState(WorkshopPreviewState::Normal),
        cx,
    )
    .await?;
    event(h, Event::WorkshopTool(None), cx).await?;
    event(h, Event::WorkshopCanvasEditing(true), cx).await?;
    event(
        h,
        Event::WorkshopWidth(item["width"].as_u64().unwrap() as u16),
        cx,
    )
    .await?;
    dispatch(h, AppEvent::AppearancePart(AppearancePartId::Overview), cx).await?;
    let generation = h.update(cx, |app, _, _| {
        app.appearance_domain.workshop_save_generation
    })?;
    event(h, Event::WorkshopSaveDraft(generation), cx).await?;
    let id = h.update(cx, |app, _, _| {
        app.shared
            .lock()
            .unwrap()
            .appearance_workspace
            .workshop
            .project
            .id
            .clone()
    })?;
    let stored: WorkshopProject = serde_json::from_slice(&fs::read(
        rt.app()
            .paths()
            .data_dir
            .join("theme-workshop/projects")
            .join(format!("{id}.json")),
    )?)?;
    anyhow::ensure!(
        stored.css == project.css,
        "{name}: saved Archive CSS differs"
    );
    shot(h, out, &format!("editor-{name}"), cx)?;
    let preview = cx
        .update(|cx| {
            cx.windows()
                .into_iter()
                .find_map(|w| w.downcast::<AppShellView>())
        })
        .ok_or_else(|| anyhow::anyhow!("Workshop preview absent"))?;
    let generic = preview.update(cx, |view, _, _| view.model.preset_id)?;
    anyhow::ensure!(
        generic == BuiltInThemePresetId::TwilightEchoDefault,
        "Workshop invented Archive preview: {generic:?}"
    );
    event(h, Event::WorkshopToggleLivePreview(true), cx).await?;
    let ui_trial = capture(h, out, &format!("ui-trial-{name}"), cx)?;
    let compiled = twilight_theme::compile_workshop_theme(&stored)?;
    let trial_theme = h.update(cx, |_, w, cx| {
        ActiveThemeState::for_window(w, cx)
            .cloned()
            .expect("trial window theme")
    })?;
    anyhow::ensure!(
        ui_trial["trial"] == true
            && ui_trial["globalWorkshop"] == false
            && ui_trial["selection"]["id"] == "builtin:aurora-reference"
            && trial_theme
                .workshop_runtime
                .as_ref()
                .is_some_and(
                    |runtime| runtime.project_id == id && runtime.compiled.css == compiled.css
                ),
        "{name}: UI trial did not apply the saved project in isolation: {ui_trial}"
    );
    event(h, Event::WorkshopToggleLivePreview(false), cx).await?;
    dispatch(
        h,
        AppEvent::Shell(ShellAction::SelectPage("local-home".into())),
        cx,
    )
    .await?;
    anyhow::ensure!(
        h.update(cx, |app, w, cx| {
            app.shared.lock().unwrap().active_tool.is_none()
                && app.shell.read(cx).theme_override.is_none()
                && ActiveThemeState::for_window(w, cx)
                    .is_some_and(|theme| theme.workshop_runtime.is_none())
        })?,
        "{name}: UI trial/editor did not restore the confirmed production page"
    );
    // The original fixture calls createWorkshopTrial on the production DOM.
    // Apply that same saved/compiled candidate to this window only, after the
    // real UI trial has ended; this capture is not a UI-button trial claim.
    h.update(cx, |app, w, cx| {
        ActiveThemeState::set_window_theme(w.window_handle().window_id(), trial_theme.clone(), cx);
        app.shell.update(cx, |shell, cx| {
            shell.theme_override = Some(trial_theme);
            cx.notify();
        });
    })?;
    home_shortcuts_probe::resize(h, item["width"].as_i64().unwrap() as i32, 900, cx).await?;
    let target = match item["archiveTarget"].as_str() {
        Some(".archive-stats") => Some("arc-stats"),
        Some(".archive-rotation") => Some("archive-section-archive-rotation"),
        Some(".archive-discover") => Some("archive-div-archive-discover"),
        _ => None,
    };
    align(h, target, cx).await?;
    if item["archiveHover"].is_string() {
        let id = h
            .update(cx, |_, _, cx| {
                cx.global::<twilight_ui::audit::NativeUiAudit>()
                    .elements
                    .iter()
                    .filter(|(key, boxes)| {
                        key.starts_with("arc-record-")
                            && boxes.first().is_some_and(|b| b[2] > 0. && b[3] > 0.)
                    })
                    .min_by(|(_, left), (_, right)| {
                        left[0][1]
                            .total_cmp(&right[0][1])
                            .then_with(|| left[0][0].total_cmp(&right[0][0]))
                    })
                    .map(|(key, _)| key.clone())
            })?
            .ok_or_else(|| anyhow::anyhow!("Archive hover target absent"))?;
        home_shortcuts_probe::move_to(h, Some(&id), cx)?;
        frame(h, cx).await?;
    }
    let state = capture(h, out, &format!("production-{name}"), cx)?;
    if item["tone"] == "dark" {
        anyhow::ensure!(state["barColors"]["ink"] == json!([247,247,242,255]),
            "{name}: the standard transport did not consume the window-local dark tone: {}", state["barColors"]);
    }
    anyhow::ensure!(
        state["trial"] == false
            && state["globalWorkshop"] == false
            && state["windowWorkshop"] == id,
        "{name}: trial isolation failed: {state}"
    );
    anyhow::ensure!(
        state["styles"]["archive-home.dashboard-wrapper"].is_object(),
        "{name}: real Archive root absent"
    );
    anyhow::ensure!(
        state["selection"]["id"] == "builtin:aurora-reference",
        "{name}: trial replaced Aurora selection"
    );
    h.update(cx, |app, w, cx| {
        ActiveThemeState::remove_window_theme(w.window_handle().window_id(), cx);
        app.shell.update(cx, |shell, cx| {
            shell.theme_override = None;
            cx.notify();
        });
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |_, w, cx| ActiveThemeState::for_window(w, cx)
            .is_some_and(|t| t.workshop_runtime.is_none()))?,
        "{name}: trial left CSS installed"
    );
    anyhow::ensure!(
        serde_json::to_value(rt.app().settings().snapshot())? == settings_before,
        "{name}: trial or scoped production capture changed persisted settings"
    );
    Ok(
        json!({"name":name,"production":state,"uiTrial":ui_trial,"savedProjectId":id,"saved":true,"trialRestored":true,"preview":"LocalDashboard",
            "method":"Real UI Workshop trial start/stop, then the same saved/compiled runtime scoped to the normal Aurora production window, matching source createWorkshopTrial injection"}),
    )
}
fn focus_state(h: H, key: &str, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    Ok(h.update(cx, |_, w, cx| {
        let focus = w.focused(cx);
        let archive = cx.global::<twilight_ui::audit::NativeUiAudit>().values.iter()
            .filter(|(_, value)| value.as_str() == "true")
            .filter_map(|(key, _)| key.strip_prefix("archive-focus-"))
            .collect::<Vec<_>>();
        json!({"key":key,"focus":format!("{focus:?}"),"archive":archive,
            "rendered":focus.is_some_and(|focus| focus.is_rendered(w)), "keyboard":w.last_input_was_keyboard()})
    })?)
}
async fn press_key(
    h: H, key: &'static str, trace: &mut Vec<serde_json::Value>, out: &Path, cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    super::super::lyrics_settings_probe::key(h, key, cx)?;
    frame(h, cx).await?;
    trace.push(focus_state(h, key, cx)?);
    fs::write(out.join("keyboard-focus-trace.json"), serde_json::to_vec_pretty(trace)?)?;
    Ok(())
}
fn has_focus(trace: &[serde_json::Value], id: &str) -> bool {
    trace.last().and_then(|step| step["archive"].as_array())
        .is_some_and(|focused| focused.iter().any(|control| control == id))
}
async fn focus_control(
    h: H, id: &str, trace: &mut Vec<serde_json::Value>, out: &Path, cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    home_shortcuts_probe::move_to(h, None, cx)?;
    h.update(cx, |_, w, cx| w.blur(cx))?;
    frame(h, cx).await?;
    trace.push(focus_state(h, "reset", cx)?);
    let mut visited = std::collections::BTreeSet::new();
    for _ in 0..80 {
        press_key(h, "tab", trace, out, cx).await?;
        if has_focus(trace, id) {
            return Ok(());
        }
        let focused = trace.last().unwrap()["focus"].as_str().unwrap();
        anyhow::ensure!(visited.insert(focused.to_owned()), "Archive Tab order repeated {focused} before reaching {id}; see keyboard-focus-trace.json");
    }
    anyhow::bail!("Archive keyboard focus never reached {id}")
}
fn navigation(h: H, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    h.update(cx, |_, w, cx| {
        let key = format!("archive-navigation-{:?}", w.window_handle().window_id());
        let value = cx.global::<twilight_ui::audit::NativeUiAudit>().values.get(&key)
            .ok_or_else(||anyhow::anyhow!("Archive navigation was not rendered"))?;
        Ok::<_,anyhow::Error>(serde_json::from_str(value)?)
    })?
}
async fn keyboard(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    let mut trace = Vec::new();
    home_shortcuts_probe::resize(h, 1180, 900, cx).await?;
    align(h, Some("archive-section-archive-rotation"), cx).await?;
    // The tabs use the source roving tabindex: only the selected tab is a
    // Tab stop. The seeded library has no recent plays, so it starts on Added.
    let selected = if navigation(h, cx)?["recent"] == true { "arc-tab-recent" } else { "arc-tab-added" };
    focus_control(h, selected, &mut trace, out, cx).await?;
    for (key, recent) in [("end", false), ("left", true), ("right", false), ("home", true)] {
        press_key(h, key, &mut trace, out, cx).await?;
        anyhow::ensure!(navigation(h,cx)?["recent"] == recent,
            "Archive {key} selected the wrong tab");
        anyhow::ensure!(has_focus(&trace, if recent { "arc-tab-recent" } else { "arc-tab-added" }),
            "Archive {key} did not move keyboard focus to the selected tab");
    }
    capture(h, out, "keyboard-tabs", cx)?;
    anyhow::ensure!(navigation(h, cx)?["visibleTracks"].as_array().is_some_and(Vec::is_empty),
        "Archive keyboard fixture expected an empty Recent tab");
    press_key(h, "tab", &mut trace, out, cx).await?;
    anyhow::ensure!(has_focus(&trace, "arc-activity-panel"),
        "Archive Tab did not skip disabled pagination to reach the empty panel");
    capture(h, out, "keyboard-empty-panel", cx)?;
    press_key(h, "shift-tab", &mut trace, out, cx).await?;
    anyhow::ensure!(has_focus(&trace, "arc-tab-recent"), "TabPanel did not return to the active tab");
    // Use the longer added shelf so one Enter and one Space each move one page.
    press_key(h, "end", &mut trace, out, cx).await?;
    press_key(h, "tab", &mut trace, out, cx).await?;
    anyhow::ensure!(has_focus(&trace, "arc-page-next"), "Archive Tab did not skip disabled Previous");
    press_key(h, "enter", &mut trace, out, cx).await?;
    anyhow::ensure!(navigation(h,cx)?["page"] == 1,
        "Archive Enter must advance exactly one page");
    capture(h, out, "keyboard-next", cx)?;
    press_key(h, "shift-tab", &mut trace, out, cx).await?;
    anyhow::ensure!(has_focus(&trace, "arc-page-prev"), "Archive Previous did not become a Tab stop");
    press_key(h, "shift-tab", &mut trace, out, cx).await?;
    anyhow::ensure!(has_focus(&trace, "arc-tab-added"), "Archive Tab order included inactive Recent");
    press_key(h, "end", &mut trace, out, cx).await?;
    anyhow::ensure!(navigation(h,cx)?["page"] == 1, "End on the selected Archive tab reset pagination");
    press_key(h, "tab", &mut trace, out, cx).await?;
    anyhow::ensure!(has_focus(&trace, "arc-page-prev"), "Archive Tab did not return to Previous");
    press_key(h, "space", &mut trace, out, cx).await?;
    anyhow::ensure!(navigation(h,cx)?["page"] == 0,
        "Archive Space must return exactly one page");
    capture(h, out, "keyboard-previous", cx)?;
    Ok(json!({"tabs":["end","left","right","home"],"enterPage":1,"spacePage":0,
        "emptyPanelFocused":true,"disabledPaginationSkipped":true,"sameTabKeptPage":true,"focusTrace":"keyboard-focus-trace.json",
        "input":"Real process-local Tab and keystrokes on the production Archive controls"}))
}
pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move|cx| {
        let result=async {
            let cases:Vec<serde_json::Value>=serde_json::from_slice(&fs::read(std::env::var("TWILIGHT_GPUI_ARCHIVE_CSS")?)?)?;
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            dispatch(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Adjust),cx).await?;
            dispatch(h,AppEvent::AppearancePreset("preset:builtin:aurora-reference".into()),cx).await?;
            // Match the original fixture's settings.update standard/user choice.
            rt.app().update_settings(|settings|settings.player_bar=Some(json!({"mode":"standard","modeSource":"user","visibility":"visible"})))?;
            h.update(cx,|app,_,cx|{
                let mut shared=app.shared.lock().unwrap();
                shared.live_bar.update(cx,|bar,_|bar.reload());
                shared.draft_bar.update(cx,|bar,_|bar.reload());
                shared.bar_preview=shared.draft_bar.read(cx).value.clone();
                drop(shared);app.sync_shell_chrome(cx);cx.notify();
            })?;
            anyhow::ensure!(rt.app().settings().snapshot().player_bar.as_ref().is_some_and(|bar|bar["mode"]=="standard"&&bar["modeSource"]=="user"),"Archive source standard/user bar preference not saved");
            event(h,Event::SettingsCommand(twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::SetThemeMode("pureWhite".into())),cx).await?;
            if h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)? {dispatch(h,AppEvent::Shell(ShellAction::ToggleMenu),cx).await?;}
            dispatch(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx).await?;
            let mut records=Vec::new();
            for item in &cases {
                records.push(Box::pin(run_case(h,&rt,&out,item,cx)).await?);
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"completed":false}))?)?;
            }
            let keyboard=keyboard(h,&out,cx).await?;
            let restored=capture(h,&out,"restored",cx)?;
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            let final_id=records.last().and_then(|record|record["savedProjectId"].as_str()).ok_or_else(||anyhow::anyhow!("final saved Archive project absent"))?;
            dispatch(h,AppEvent::AppearancePreset(format!("workshop:{final_id}")),cx).await?;
            event(h,Event::ToggleFullPreview(false),cx).await?;
            let final_project=h.update(cx,|app,_,_|Box::new(app.shared.lock().unwrap().appearance_workspace.workshop.project.clone()))?;
            anyhow::ensure!(final_project.id==final_id,"final saved project selection changed before Apply");
            let install=Box::pin(home_shelves_css_probe::apply_workshop(h,&rt,cx)).await?;
            dispatch(h,AppEvent::Shell(ShellAction::SelectPage("local-home".into())),cx).await?;
            let applied=capture(h,&out,"applied-route",cx)?;
            anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).model.preset_id==BuiltInThemePresetId::TwilightEchoDefault)?,"Apply did not select original default LocalDashboard route: {applied}");
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"restored":restored,"applied":applied,"install":install,"completed":false}))?)?;
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            dispatch(h,AppEvent::AppearancePreset(format!("workshop:{}",final_project.id)),cx).await?;
            let reopened=Box::pin(home_shelves_css_probe::reopened_workshop(h,&rt,&final_project,cx)).await?;
            shot(h,&out,"reopened-editor",cx)?;
            dispatch(h,AppEvent::Shell(ShellAction::SelectPage("local-home".into())),cx).await?;
            let reopened_route=capture(h,&out,"reopened-route",cx)?;
            anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).model.preset_id==BuiltInThemePresetId::TwilightEchoDefault)?,"reopen changed installed LocalDashboard route");
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            dispatch(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Adjust),cx).await?;
            dispatch(h,AppEvent::AppearancePreset("preset:builtin:aurora-reference".into()),cx).await?;
            dispatch(h,AppEvent::Shell(ShellAction::SelectPage("local-home".into())),cx).await?;
            let builtin=capture(h,&out,"installed-switched-to-aurora",cx)?;
            anyhow::ensure!(builtin["selection"]["id"]=="builtin:aurora-reference"&&builtin["globalWorkshop"]==false,"built-in selection retained installed Workshop CSS: {builtin}");
            anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).model.preset_id==BuiltInThemePresetId::AuroraReference)?,"switch to Aurora lost Archive route");
            let retained_registry=Box::pin(home_shelves_css_probe::package_registry(&rt,&final_project,true,cx)).await?;
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            dispatch(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Adjust),cx).await?;
            dispatch(h,AppEvent::AppearancePreset(format!("plugin:com.twilightecho.theme.user-{}:custom",final_project.id)),cx).await?;
            dispatch(h,AppEvent::Shell(ShellAction::SelectPage("local-home".into())),cx).await?;
            let selected_again=capture(h,&out,"installed-selected-again",cx)?;
            let compiled=twilight_theme::compile_workshop_theme(&final_project)?;
            anyhow::ensure!(h.update(cx,|app,w,cx|app.local_pages.read(cx).model.preset_id==BuiltInThemePresetId::TwilightEchoDefault&&ActiveThemeState::for_window(w,cx).is_some_and(|t|t.workshop_runtime.as_ref().is_some_and(|runtime|runtime.project_id==final_project.id&&runtime.compiled.css==compiled.css)))?,"selecting installed theme did not restore its CSS: {selected_again}");
            let selected_registry=Box::pin(home_shelves_css_probe::package_registry(&rt,&final_project,true,cx)).await?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"keyboard":keyboard,"restored":restored,"applied":applied,"install":install,"reopened":reopened,"reopenedRoute":reopened_route,"builtinAfterApply":builtin,"retainedRegistry":retained_registry,"selectedAgain":selected_again,"selectedRegistry":selected_registry,"completed":true,"hidden":true}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=capture(h,&out,"failure-archive-css",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
