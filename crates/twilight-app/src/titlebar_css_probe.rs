//! Original titlebar CSS through real Workshop persistence and native controls.
use super::library_css_probe::{event, frames, resize};
use super::*;
use appearance_controller::Event;
use serde_json::Value;
use twilight_theme::WorkshopProject;
use twilight_ui::workspaces::{
    appearance_workspace::AppearanceWorkspaceTab, settings_workspace::AppearanceSettingsCommand,
};
#[path = "titlebar_connections_probe.rs"]
mod connections;
#[path="workshop_nesting_probe.rs"] mod nesting;

fn pointer(h: H, id: Option<&str>, phase: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let p = if let Some(id) = id {
            let elements = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
            let b = elements
                .get(&format!("window:{:?}:{id}", w.window_handle().window_id()))
                .or_else(|| elements.get(id))
                .and_then(|r| r.first())
                .ok_or_else(|| anyhow::anyhow!("titlebar control {id} absent"))?;
            gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.))
        } else {
            gpui::point(px(14.), px(60.))
        };
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        if matches!(phase, "down" | "click") {
            w.dispatch_event(
                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                    position: p,
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        if matches!(phase, "up" | "click") {
            w.dispatch_event(
                gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                    position: p,
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn state(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx, |_, w, cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .values
            .get(&format!(
                "window:{:?}:titlebar-state-{id}",
                w.window_handle().window_id()
            ))
            .and_then(|v| serde_json::from_str(v).ok())
            .unwrap_or(Value::Null)
    })
    .map_err(Into::into)
}
async fn focus(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    pointer(h, None, "move", cx)?;
    cx.update_window(h.into(), |_, w, cx| w.blur(cx))?;
    for _ in 0..70 {
        super::super::lyrics_settings_probe::key(h, "tab", cx)?;
        cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        if state(h, id, cx)?["focusVisible"] == true {
            return Ok(());
        }
    }
    anyhow::bail!("Tab did not reach {id}: {}", state(h, id, cx)?)
}
fn snap(h: H, out: &Path, name: &str, source: &Value, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    shot(h, out, name, cx)?;
    let native=h.update(cx,|app,w,cx|{
        let audit=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let prefix=format!("window:{:?}:",w.window_handle().window_id());
        let styles=audit.iter().filter_map(|(key,value)|{
            let k=key.strip_prefix(&prefix)?;
            if !["title-bar","titlebar-pseudo-","back-btn","menu-btn","login-btn","settings-btn","plugins-btn","control-btn","theme-icon.title-bar-icon","window-control-icon","page-dock"].iter().any(|p|k.starts_with(p)){return None;}
            Some((k.to_owned(),json!({"properties":value.properties,"fontPx":value.font_px,"variables":value.variables})))
        }).collect::<std::collections::BTreeMap<_,_>>();
        let ui=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let marks=ui.elements.iter().filter_map(|(k,v)|{let k=k.strip_prefix(&prefix)?;(k.starts_with("tb-")||k.starts_with("titlebar-")).then_some((k,v))}).collect::<std::collections::BTreeMap<_,_>>();
        let values=ui.values.iter().filter_map(|(k,v)|{let k=k.strip_prefix(&prefix)?;k.starts_with("titlebar-").then_some((k,v))}).collect::<std::collections::BTreeMap<_,_>>();
        json!({"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"styles":styles,"shell":app.shell.read(cx).model,"marks":marks,"values":values})
    })?;
    let value = json!({"name":name,"source":source,"native":native});
    fs::write(
        out.join(format!("{name}-receipt.json")),
        serde_json::to_vec_pretty(&value)?,
    )?;
    Ok(value)
}
async fn home(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.set_active_tool(None, cx);
        app.navigate_page_root("local-home", false, cx);
        app.history_back.clear();
        app.history_forward.clear();
        app.sync_shell_chrome(cx);
        if app.shell.read(cx).model.menu_open {
            push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu));
        }
    })?;
    frames(h, cx).await
}
async fn apply(
    h: H,
    rt: &TwilightRuntime,
    project: WorkshopProject,
    cx: &mut AsyncApp,
) -> anyhow::Result<String> {
    let css = project.css.clone();
    h.update(cx, |app, _, cx| {
        app.set_active_tool(Some(TitleBarTool::Appearance), cx)
    })?;
    frames(h, cx).await?;
    action(
        h,
        AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),
        cx,
    )
    .await?;
    event(h, Event::WorkshopImported(Ok(project)), cx).await?;
    let generation = h.update(cx, |app, _, _| {
        app.appearance_domain.workshop_save_generation
    })?;
    event(h, Event::WorkshopSaveDraft(generation), cx).await?;
    let adopted = h.update(cx, |app, _, _| {
        app.shared
            .lock()
            .unwrap()
            .appearance_workspace
            .workshop
            .project
            .clone()
    })?;
    let stored: WorkshopProject = serde_json::from_slice(&fs::read(
        rt.app()
            .paths()
            .data_dir
            .join("theme-workshop/projects")
            .join(format!("{}.json", adopted.id)),
    )?)?;
    anyhow::ensure!(stored.css == css, "saved titlebar CSS differs");
    event(h, Event::WorkshopApply, cx).await?;
    home(h, cx).await?;
    Ok(adopted.id)
}
async fn tone(h: H, dark: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| {
        push_event(
            &app.event_queue,
            AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                AppearanceSettingsCommand::SetThemeMode(
                    if dark { "dark" } else { "pureWhite" }.into(),
                ),
            )),
        )
    })?;
    frames(h, cx).await
}

pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move|cx|{
        let result=async{
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_TITLEBAR_CSS_CASES")?);
            let fixture:Value=serde_json::from_slice(&fs::read(&input)?)?;
            if std::env::var_os("TWILIGHT_GPUI_WORKSHOP_NESTING").is_some(){
                let result=nesting::exercise(h,&rt,&out,&fixture,cx).await;
                if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));}
                cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;return result;
            }
            let cases=fixture["records"].as_array().ok_or_else(||anyhow::anyhow!("titlebar source cases missing"))?;
            if std::env::var_os("TWILIGHT_GPUI_TITLEBAR_MOTION").is_some()||std::env::var_os("TWILIGHT_GPUI_TITLEBAR_SURFACES").is_some(){
                let project=if std::env::var_os("TWILIGHT_GPUI_TITLEBAR_SURFACES").is_some(){"baseline"}else{"authored"};
                apply(h,&rt,serde_json::from_value(fixture["projects"][project].clone())?,cx).await?;
                let theme=cx.update(|cx|cx.global::<ActiveThemeState>().clone());
                let connections=connections::run(&out,theme,cx).await?;
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"motionOnly":true,"source":input,"windowConnections":connections,"hidden":true}))?)?;
                cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;return Ok::<_,anyhow::Error>(());
            }
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            resize(h,hwnd,1180,cx).await?;home(h,cx).await?;
            let mut records=vec![snap(h,&out,"built-in-default",&Value::Null,cx)?];
            let mut current=String::new();let mut saved_id=String::new();
            let dock_only=std::env::var_os("TWILIGHT_GPUI_TITLEBAR_DOCK").is_some();
            for case in cases {
                let name=case["name"].as_str().unwrap();let key=case["projectKey"].as_str().unwrap();
                if dock_only&&!matches!(name,"authored"|"dock-wide"|"dock-active"|"dock-1020"|"dock-640"|"immersive"){continue;}
                eprintln!("titlebar-css: {name}");
                if current!=key{saved_id=apply(h,&rt,serde_json::from_value(fixture["projects"][key].clone())?,cx).await?;current=key.into();}
                resize(h,hwnd,case["computed"]["viewport"][0].as_i64().unwrap() as i32,cx).await?;
                match name {
                    "menu-hover"=>pointer(h,Some("tb-menu"),"move",cx)?,
                    "menu-pressed"=>pointer(h,Some("tb-menu"),"down",cx)?,
                    "menu-open"=>{pointer(h,Some("tb-menu"),"up",cx)?;frames(h,cx).await?;anyhow::ensure!(h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)?,"pointer menu did not open");},
                    "menu-focus"=>{
                        pointer(h,Some("tb-menu"),"click",cx)?;frames(h,cx).await?;focus(h,"tb-menu",cx).await?;
                    },
                    "settings-active"=>{pointer(h,Some("tb-settings"),"click",cx)?;frames(h,cx).await?;anyhow::ensure!(h.update(cx,|app,_,cx|app.shell.read(cx).model.active_tool==Some(TitleBarTool::Settings))?,"settings caption did not activate");},
                    "settings-back"=>{pointer(h,Some("tb-back"),"click",cx)?;frames(h,cx).await?;anyhow::ensure!(h.update(cx,|app,_,cx|app.shell.read(cx).model.active_tool.is_none())?,"caption Back did not close settings");},
                    "notifications-open"=>{pointer(h,Some("tb-notifications"),"click",cx)?;frames(h,cx).await?;anyhow::ensure!(h.update(cx,|app,_,cx|app.shell.read(cx).model.notifications_open)?,"notifications did not open");},
                    "close-hover"=>{pointer(h,Some("tb-notifications"),"click",cx)?;frames(h,cx).await?;pointer(h,Some("tb-close"),"move",cx)?;},
                    "authored-dark"=>tone(h,true,cx).await?,
                    "local-variables"=>tone(h,false,cx).await?,
                    "dock-wide"=>{
                        pointer(h,Some("tb-appearance"),"click",cx)?;frames(h,cx).await?;
                        action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Adjust),cx).await?;
                    },
                    "dock-active"=>{
                        pointer(h,Some("tb-cpill-toggle-3d-preview"),"click",cx)?;frames(h,cx).await?;
                        anyhow::ensure!(h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.camera.exploded_3d)?,"actual PageDock 3D action did not activate");
                    },
                    "immersive"=>{
                        pointer(h,Some("tb-back"),"click",cx)?;frames(h,cx).await?;
                        click(h,"pb-cover",cx)?;frames(h,cx).await?;
                        anyhow::ensure!(h.update(cx,|app,_,cx|app.shell.read(cx).model.window.immersive)?,"cover click did not enter immersive caption");
                    },
                    _=>{}
                }
                if !matches!(name,"menu-hover"|"menu-pressed"|"menu-focus"|"close-hover"){pointer(h,None,"move",cx)?;cx.update_window(h.into(),|_,w,cx|w.blur(cx))?;}
                frames(h,cx).await?;
                records.push(snap(h,&out,name,&case["computed"],cx)?);
                if name=="menu-focus"{
                    anyhow::ensure!(state(h,"tb-menu",cx)?["focusVisible"]==true,"menu focus not visible");
                    let before=h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)?;
                    super::super::lyrics_settings_probe::key(h,"enter",cx)?;frames(h,cx).await?;
                    anyhow::ensure!(h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)?!=before,"Enter did not toggle menu exactly once");
                    records.push(snap(h,&out,"menu-enter",&Value::Null,cx)?);
                    super::super::lyrics_settings_probe::key(h,"space",cx)?;frames(h,cx).await?;
                    anyhow::ensure!(h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)?==before,"Space did not toggle menu exactly once");
                    records.push(snap(h,&out,"menu-space",&Value::Null,cx)?);
                }
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":false,"records":records}))?)?;
            }
            if dock_only{
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"source":input,"records":records,"targetedDockRegression":true,"hidden":true}))?)?;
                cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;return Ok::<_,anyhow::Error>(());
            }
            // The reopened project is loaded by its saved identity, not replaced
            // with the in-memory fixture before checking the editor readback.
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
            action(h,AppEvent::AppearancePreset(format!("workshop:{saved_id}")),cx).await?;
            anyhow::ensure!(h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.css.clone())?==fixture["projects"][&current]["css"].as_str().unwrap(),"reopened titlebar CSS differs");
            event(h,Event::WorkshopUninstall,cx).await?;home(h,cx).await?;
            anyhow::ensure!(cx.update(|cx|cx.global::<ActiveThemeState>().workshop_runtime.is_none()),"uninstall retained titlebar CSS");
            pointer(h,Some("tb-menu"),"move",cx)?;frames(h,cx).await?;
            records.push(snap(h,&out,"uninstalled-hover",&Value::Null,cx)?);
            let theme=cx.update(|cx|cx.global::<ActiveThemeState>().clone());
            let window_connections=connections::run(&out,theme,cx).await?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"source":input,"records":records,"windowConnections":window_connections,"checks":{"savedReadback":true,"reopened":true,"applied":true,"uninstalled":true,"realMenuPointer":true,"realBack":true,"keyboardEnter":true,"keyboardSpace":true},"hidden":true}))?)?;
            h.update(cx,|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=snap(h,&out,"failure-titlebar",&Value::Null,cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
