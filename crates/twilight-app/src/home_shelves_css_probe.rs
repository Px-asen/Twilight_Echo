//! Original saved shelf CSS in the live Workshop source window and installed home.
use super::*;
use appearance_controller::Event;
use gpui::{AnyWindowHandle, PlatformInput, ScrollDelta, ScrollEvent, point};
use twilight_theme::{ThemeTone, WorkshopProject, WorkshopSurface};
use twilight_ui::workspaces::appearance_workspace::{AppearancePartId, WorkshopPreviewState};

fn package_selection(project: &WorkshopProject) -> twilight_theme::ThemeSelection {
    twilight_theme::ThemeSelection::Plugin {
        plugin_id: format!("com.twilightecho.theme.user-{}", project.id),
        theme_id: "custom".into(),
    }
}

fn same_content(actual: &WorkshopProject, expected: &WorkshopProject) -> bool {
    let mut expected = expected.clone();
    expected.revision = actual.revision;
    expected.updated_at = actual.updated_at.clone();
    expected.last_applied = actual.last_applied.clone();
    *actual == expected
}

pub(super) async fn package_registry(
    rt: &Arc<TwilightRuntime>,
    project: &WorkshopProject,
    installed: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    let manager = rt.plugin_manager().clone();
    let descriptors = cx
        .update(|cx| {
            gpui_tokio::Tokio::spawn(cx, async move {
                tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    manager.list_descriptors(),
                )
                .await
            })
        })
        .await??;
    let plugin_id = format!("com.twilightecho.theme.user-{}", project.id);
    let descriptor = descriptors.iter().find(|p| p.manifest.id == plugin_id);
    if !installed {
        anyhow::ensure!(
            descriptor.is_none(),
            "uninstall retained registry entry {plugin_id}"
        );
        return Ok(json!({"pluginId":plugin_id,"present":false}));
    }
    let descriptor = descriptor
        .ok_or_else(|| anyhow::anyhow!("installed registry entry absent: {plugin_id}"))?;
    anyhow::ensure!(
        descriptor.enabled && descriptor.error.is_none(),
        "theme plugin is not enabled: {descriptor:?}"
    );
    anyhow::ensure!(
        descriptor.manifest.version == project.version,
        "installed theme version differs"
    );
    let theme = descriptor
        .manifest
        .contributes
        .as_ref()
        .and_then(|v| v["themes"].as_array())
        .and_then(|themes| themes.iter().find(|v| v["id"] == "custom"))
        .ok_or_else(|| anyhow::anyhow!("installed custom theme contribution absent"))?;
    anyhow::ensure!(
        theme["stylesheet"] == "theme.css",
        "installed theme stylesheet differs"
    );
    let compiled = twilight_theme::compile_workshop_theme(project)?;
    anyhow::ensure!(
        fs::read_to_string(descriptor.paths.version_root.join("theme.css"))? == compiled.css,
        "installed package CSS differs from saved project"
    );
    Ok(
        json!({"pluginId":plugin_id,"themeId":"custom","version":descriptor.manifest.version,"enabled":descriptor.enabled,"source":descriptor.source,"stylesheet":"theme.css","cssReadback":true}),
    )
}

pub(super) async fn apply_workshop(
    h: H,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    let project = h.update(cx, |app, _, _| {
        Box::new(
            app.shared
                .lock()
                .unwrap()
                .appearance_workspace
                .workshop
                .project
                .clone(),
        )
    })?;
    let expected = package_selection(&project);
    let compiled = twilight_theme::compile_workshop_theme(&project)?;
    event(h, Event::WorkshopApply, cx).await?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(25);
    let state = loop {
        frame(h, cx).await?;
        let (ready, error, state) = h.update(cx, |app, _, cx| {
            let shared = app.shared.lock().unwrap();
            let model = &shared.appearance_workspace;
            let applied = app.appearance_domain.applied_workshop.as_ref();
            let theme = ActiveThemeState::global(cx);
            let pending = app.workshop_package_pending();
            let same = applied.is_some_and(|p| same_content(p, &project));
            let metadata = applied.and_then(|p| p.last_applied.as_ref());
            let ready = !pending && same
                && model.workshop_applied_id.as_deref() == Some(project.id.as_str())
                && metadata.is_some()
                && app.appearance_domain.library.active_theme == expected
                && theme.selection == expected
                && theme.workshop_runtime.as_ref().is_some_and(|runtime| runtime.project_id == project.id && runtime.compiled.css == compiled.css);
            (ready, model.source_error.clone(), json!({"pending":pending,"sameProject":same,"appliedId":model.workshop_applied_id,"selection":theme.selection,"lastApplied":metadata}))
        })?;
        anyhow::ensure!(error.is_empty(), "Workshop Apply failed: {error}");
        if ready && rt.app().settings().snapshot().active_theme == expected {
            break state;
        }
        anyhow::ensure!(
            std::time::Instant::now() < deadline,
            "Workshop Apply timed out: {state}"
        );
    };
    let registry = package_registry(rt, &project, true, cx).await?;
    Ok(json!({"state":state,"registry":registry}))
}

pub(super) async fn reopened_workshop(
    h: H,
    rt: &Arc<TwilightRuntime>,
    expected: &WorkshopProject,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    let project = h.update(cx, |app, _, _| {
        Box::new(
            app.shared
                .lock()
                .unwrap()
                .appearance_workspace
                .workshop
                .project
                .clone(),
        )
    })?;
    anyhow::ensure!(
        same_content(&project, expected),
        "reopen changed the saved Workshop project: expected id={}, actual id={}, expected name={:?}, actual name={:?}, cssMatches={}, baseMatches={}, valuesMatch={}, tokensMatch={}",
        expected.id,
        project.id,
        expected.name,
        project.name,
        project.css == expected.css,
        project.base == expected.base,
        project.values == expected.values,
        project.tokens == expected.tokens,
    );
    let selection = package_selection(&project);
    anyhow::ensure!(
        rt.app().settings().snapshot().active_theme == selection,
        "reopen changed the installed theme selection"
    );
    anyhow::ensure!(
        appearance_controller::load_theme_library(&rt.app().paths().data_dir).active_theme
            == selection,
        "saved theme library selection differs after reopen"
    );
    let stored: Box<WorkshopProject> = serde_json::from_slice(&fs::read(
        rt.app()
            .paths()
            .data_dir
            .join("theme-workshop/projects")
            .join(format!("{}.json", project.id)),
    )?)?;
    anyhow::ensure!(
        same_content(&stored, &project),
        "reopened project differs from saved file"
    );
    let registry = package_registry(rt, &project, true, cx).await?;
    Ok(json!({"projectId":project.id,"cssReadback":true,"selection":selection,"registry":registry}))
}

async fn uninstall_workshop(
    h: H,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    let project = h
        .update(cx, |app, _, _| {
            app.appearance_domain.applied_workshop.clone().map(Box::new)
        })?
        .ok_or_else(|| anyhow::anyhow!("no applied Workshop project to uninstall"))?;
    let removed = package_selection(&project);
    event(h, Event::WorkshopUninstall, cx).await?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(25);
    loop {
        frame(h, cx).await?;
        let (ready, error, state) = h.update(cx, |app, _, cx| {
            let shared = app.shared.lock().unwrap();
            let model = &shared.appearance_workspace;
            let theme = ActiveThemeState::global(cx);
            (
                !app.workshop_package_pending()
                    && app.appearance_domain.applied_workshop.is_none()
                    && model.workshop_applied_id.is_none()
                    && theme.workshop_runtime.is_none()
                    && theme.selection != removed,
                model.source_error.clone(),
                json!({"pending":app.workshop_package_pending(),"appliedId":model.workshop_applied_id,"snapshotId":app.appearance_domain.applied_workshop.as_ref().map(|p|&p.id),"selectedSource":model.selected_preset_id,"globalSelection":theme.selection,"globalWorkshop":theme.workshop_runtime.as_ref().map(|p|&p.project_id),"librarySelection":app.appearance_domain.library.active_theme}),
            )
        })?;
        anyhow::ensure!(error.is_empty(), "Workshop uninstall failed: {error}");
        if ready && rt.app().settings().snapshot().active_theme != removed {
            break;
        }
        anyhow::ensure!(
            std::time::Instant::now() < deadline,
            "Workshop uninstall timed out: {state}; settings={:?}",
            rt.app().settings().snapshot().active_theme
        );
    }
    package_registry(rt, &project, false, cx).await
}

async fn action(h: H, value: AppEvent, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| push_event(&app.event_queue, value))?;
    frame(h, cx).await?;
    frame(h, cx).await?;
    let editor = h.update(cx, |app, _, _| {
        let shared = app.shared.lock().unwrap();
        shared.active_tool == Some(TitleBarTool::Appearance)
            && !shared.appearance_workspace.full_window_preview
    })?;
    if editor {
        anyhow::ensure!(
            cx.update(|cx| cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get("appearance-native-state")
                .is_some_and(|values| values.first().is_some_and(|value| value[0] > 0.))),
            "visible Workshop editor did not render its source window"
        );
    }
    Ok(())
}

async fn event(h: H, value: Event, cx: &mut AsyncApp) -> anyhow::Result<()> {
    action(h, AppEvent::AppearanceDomainEvent(value), cx).await
}

fn target(item: &serde_json::Value, preview: bool) -> &'static str {
    match item["target"].as_str().unwrap_or("recent") {
        "footprint" => "home-footprint-grid",
        "calendar" => "home-calendar-panel",
        "gallery" if !preview => "home-gallery-grid",
        _ => "home-recent-section",
    }
}
fn hovered(item: &serde_json::Value, preview: bool) -> Option<&'static str> {
    if item["hover"].is_null() || (preview && item["previewHoverObserved"] != true) {
        return None;
    }
    match item["target"].as_str()? {
        "recent" => Some("home-recent-0"),
        "footprint" => Some("home-rank-0"),
        "calendar" => Some("home-day-2026-11-01"),
        "gallery" if !preview => Some("home-gallery-0"),
        _ => None,
    }
}

fn preview_window(cx: &mut AsyncApp) -> anyhow::Result<WindowHandle<AppShellView>> {
    cx.update(|cx| {
        cx.windows()
            .into_iter()
            .find_map(|w| w.downcast::<AppShellView>())
    })
    .ok_or_else(|| anyhow::anyhow!("real Workshop source window absent"))
}

fn draw(handle: AnyWindowHandle, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(handle, |_, w, cx| {
        hidden(w)?;
        w.refresh();
        w.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

fn move_to(handle: AnyWindowHandle, id: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(handle, |_, w, cx| {
        let position = if let Some(id) = id {
            let b = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|v| v.first())
                .ok_or_else(|| anyhow::anyhow!("missing shelf input {id}"))?;
            point(px(b[0] + b[2] * 0.5), px(b[1] + b[3] * 0.5))
        } else {
            point(px(10.), px(42.))
        };
        w.dispatch_event(
            PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

async fn align(handle: AnyWindowHandle, id: &str, y: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..4 {
        draw(handle, cx)?;
        let delta = cx.update_window(handle, |_, w, cx| {
            let b = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|v| v.first())
                .ok_or_else(|| anyhow::anyhow!("missing shelf framing {id}"))?;
            let delta = y - b[1];
            w.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(w.viewport_size().width / 2., px(350.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(delta)
        })??;
        cx.background_executor()
            .timer(std::time::Duration::from_millis(90))
            .await;
        if delta.abs() < 0.75 {
            break;
        }
    }
    move_to(handle, None, cx)?;
    draw(handle, cx)
}

fn capture(
    handle: AnyWindowHandle,
    out: &Path,
    name: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    draw(handle, cx)?;
    cx.update_window(handle,|_,w,cx|{
        hidden(w)?;
        let prefix=format!("window:{:?}:",w.window_handle().window_id());
        let node_prefix=format!("home-css-node-{:?}-",w.window_handle().window_id());
        let styles=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let styles=styles.iter().filter_map(|(k,s)|k.strip_prefix(&prefix).map(|key|(key.to_owned(),json!({"properties":s.properties,"font":s.font_px,"unsupported":s.patch.unsupported_values})))).collect::<std::collections::BTreeMap<_,_>>();
        let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let state=json!({"name":name,"hidden":true,"windowId":format!("{:?}",w.window_handle().window_id()),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"styles":styles,"marks":audit.elements.iter().filter(|(k,_)|k.starts_with("home-")).collect::<std::collections::BTreeMap<_,_>>(),"values":audit.values.iter().filter(|(k,_)|k.starts_with("home-recent-")||k.starts_with("home-gallery-")||k.starts_with("home-css-unsupported")||k.starts_with(&node_prefix)).collect::<std::collections::BTreeMap<_,_>>()});
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&state)?)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_,anyhow::Error>(state)
    })?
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
            let cases:serde_json::Value=serde_json::from_slice(&fs::read(std::env::var("TWILIGHT_GPUI_HOME_SHELVES_CSS")?)?)?;
            let cases=cases.as_array().ok_or_else(||anyhow::anyhow!("missing original saved shelf cases"))?;
            let mut records=Vec::new();let mut production=Vec::new();let mut installs=Vec::new();
            for item in cases {
                let name=item["name"].as_str().unwrap();let width=item["width"].as_u64().unwrap() as u16;
                unsafe {std::env::set_var("TWILIGHT_GPUI_HOME_SHELVES_PREVIEW_TARGET",target(item,true));}
                let tone=if item["tone"]=="dark"{ThemeTone::Dark}else{ThemeTone::PureWhite};
                home_shortcuts_probe::resize(h,1264,727,cx).await?;
                h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
                action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx).await?;
                let project:WorkshopProject=serde_json::from_value(item["project"].clone())?;
                event(h,Event::WorkshopImported(Ok(project.clone())),cx).await?;
                action(h,AppEvent::AppearanceTone(tone),cx).await?;
                event(h,Event::WorkshopSelectSurface(WorkshopSurface::LocalHome),cx).await?;
                event(h,Event::WorkshopPreviewState(WorkshopPreviewState::Normal),cx).await?;
                event(h,Event::WorkshopTool(None),cx).await?;
                event(h,Event::WorkshopCanvasEditing(true),cx).await?;
                action(h,AppEvent::AppearancePart(AppearancePartId::Overview),cx).await?;
                event(h,Event::WorkshopWidth(width),cx).await?;
                for _ in 0..5{frame(h,cx).await?;}
                let generation=h.update(cx,|app,_,_|app.appearance_domain.workshop_save_generation)?;
                event(h,Event::WorkshopSaveDraft(generation),cx).await?;
                let adopted=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
                let stored:WorkshopProject=serde_json::from_slice(&fs::read(rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{}.json",adopted.id)))?)?;
                anyhow::ensure!(stored.css==project.css,"{name}: saved CSS differs");
                let preview=preview_window(cx)?;
                preview.update(cx,|view,_,cx|{view.preview_layer=Some(twilight_shell::ShellPreviewLayer::All);cx.notify();})?;
                align(preview.into(),target(item,true),80.,cx).await?;
                move_to(preview.into(),hovered(item,true),cx)?;
                cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                let state=capture(preview.into(),&out,&format!("preview-{name}"),cx)?;
                anyhow::ensure!(state["styles"]["chart-row"].is_object(),"{name}: original fallback preview ranks absent");
                anyhow::ensure!(!state["styles"]["gallery-tile"].is_object(),"{name}: preview invented source-absent albumShelf");
                let editor_source=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("home-css-preview-shelves").cloned()).ok_or_else(||anyhow::anyhow!("{name}: editor shelf source was not captured"))?;
                let editor_source:serde_json::Value=serde_json::from_str(&editor_source)?;
                anyhow::ensure!(editor_source["target"].as_str()==Some(target(item,true))&&editor_source["viewport"][0].as_f64()==Some(f64::from(width)),"{name}: editor captured wrong source: {editor_source}");
                let editor_y=editor_source["bounds"][1].as_f64().ok_or_else(||anyhow::anyhow!("{name}: editor source bounds absent"))?;
                let preview_y=state["marks"][target(item,true)][0][1].as_f64().ok_or_else(||anyhow::anyhow!("{name}: preview bounds absent"))?;
                anyhow::ensure!((editor_y-preview_y).abs()<1.,"{name}: editor source at {editor_y}, preview at {preview_y}");
                frame(h,cx).await?;
                shot(h,&out,&format!("editor-{name}"),cx)?;
                records.push(json!({"name":name,"source":item["computed"],"native":state,"editorSource":editor_source,"savedReadback":true,"previewAlbumShelf":"absent in original previewTracks contract"}));
                installs.push(json!({"name":name,"package":Box::pin(apply_workshop(h,&rt,cx)).await?}));
                action(h,AppEvent::AppearanceDomainEvent(Event::SettingsCommand(twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::SetThemeMode(if tone==ThemeTone::Dark{"dark"}else{"pureWhite"}.into()))),cx).await?;
                action(h,AppEvent::Shell(ShellAction::SelectPage("local-home".into())),cx).await?;
                if h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)? {action(h,AppEvent::Shell(ShellAction::ToggleMenu),cx).await?;}
                home_shortcuts_probe::resize(h,width as i32,900,cx).await?;
                align(h.into(),target(item,false),80.,cx).await?;
                move_to(h.into(),hovered(item,false),cx)?;
                for _ in 0..3{frame(h,cx).await?;}
                let state=capture(h.into(),&out,&format!("production-{name}"),cx)?;
                anyhow::ensure!(state["styles"]["fresh-name"].is_object()&&state["styles"]["gallery-name"].is_object(),"{name}: installed home shelves absent");
                production.push(state);
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"production":production,"installs":installs,"completed":false}))?)?;
            }
            unsafe {std::env::remove_var("TWILIGHT_GPUI_HOME_SHELVES_PREVIEW_TARGET");}
            let author=cases.iter().find(|v|v["name"]=="recent-author").unwrap();
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            for _ in 0..3{frame(h,cx).await?;}
            let author_project:Box<WorkshopProject>=serde_json::from_value(author["project"].clone())?;
            event(h,Event::WorkshopImported(Ok(*author_project.clone())),cx).await?;
            let author_project=h.update(cx,|app,_,_|Box::new(app.shared.lock().unwrap().appearance_workspace.workshop.project.clone()))?;
            let reapplied=Box::pin(apply_workshop(h,&rt,cx)).await?;
            action(h,AppEvent::Shell(ShellAction::SelectPage("local-home".into())),cx).await?;
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            for _ in 0..3{frame(h,cx).await?;}
            let reopened=Box::pin(reopened_workshop(h,&rt,&author_project,cx)).await?;
            let uninstalled=Box::pin(uninstall_workshop(h,&rt,cx)).await?;
            action(h,AppEvent::Shell(ShellAction::SelectPage("local-home".into())),cx).await?;
            anyhow::ensure!(h.update(cx,|_,w,cx|ActiveThemeState::for_window(w,cx).is_some_and(|t|t.workshop_runtime.is_none()))?,"uninstall retained author stylesheet");
            align(h.into(),"home-recent-section",80.,cx).await?;
            let restored=capture(h.into(),&out,"uninstalled-home",cx)?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"production":production,"installs":installs,"reapplied":reapplied,"reopenReadback":reopened,"uninstallRegistry":uninstalled,"restored":restored,"completed":true,"savedReadback":true,"applied":true,"reopened":true,"uninstalled":true,"output":"bridge-pcm"}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=shot(h,&out,"failure-home-shelves-css",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
