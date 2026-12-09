//! Authored shell CSS through the real Workshop apply/uninstall lifecycle.
use super::*;
use appearance_controller::Event;
use gpui::{MouseMoveEvent, PlatformInput, point};
use twilight_theme::WorkshopProject;

type F<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + 'a>>;
fn event(h: H, e: Event, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(action(h, AppEvent::AppearanceDomainEvent(e), cx))
}
fn frames(h: H, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(async move {
        frame(h, cx).await?;
        frame(h, cx).await
    })
}
fn mouse(h: H, target: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let pos = if let Some(id) = target {
            let rect = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|r| r.first())
                .ok_or_else(|| anyhow::anyhow!("missing shell target {id}"))?;
            point(px(rect[0] + rect[2] / 2.), px(rect[1] + rect[3] / 2.))
        } else {
            point(px(630.), px(15.))
        };
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: pos,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })?
}
fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    shot(h, out, &format!("gpui-{name}"), cx)?;
    let computed = cx.update(|cx| {
        cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>()
            .0
            .lock()
            .iter()
            .map(|(key, value)| {
                (
                    key.clone(),
                    json!({"properties":value.properties,"patch":format!("{:?}",value.patch)}),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    });
    let state=h.update(cx,|app,_,cx| {
        let shell=app.shell.read(cx);
        json!({"name":name,"mode":shell.model.player_bar_mode,"menuOpen":shell.model.menu_open,"active":shell.model.active_page_id,
            "expanded":shell.model.expanded_groups,"computed":computed,
            "geometry":cx.global::<twilight_ui::audit::NativeUiAudit>().elements})
    })?;
    fs::write(
        out.join(format!("{name}-computed.json")),
        serde_json::to_vec_pretty(&state)?,
    )?;
    Ok(state)
}
async fn show_menu(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    if !h.update(cx, |app, _, cx| app.shell.read(cx).model.menu_open)? {
        h.update(cx, |app, _, _| {
            push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu))
        })?;
    }
    frames(h, cx).await
}
async fn apply(
    h: H,
    rt: &TwilightRuntime,
    project: WorkshopProject,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.set_active_tool(Some(TitleBarTool::Appearance), cx)
    })?;
    settle(h, cx).await?;
    if !h.update(cx, |app, _, _| {
        let shared = app.shared.lock().unwrap();
        shared.appearance_workspace.active_tab == AppearanceWorkspaceTab::Workshop
            && shared.appearance_workspace.workshop.project.id == project.id
    })? {
        Box::pin(action(
            h,
            AppEvent::AppearancePreset(format!("workshop:{}", project.id)),
            cx,
        ))
        .await?;
    }
    anyhow::ensure!(
        h.update(cx, |app, _, _| app
            .shared
            .lock()
            .unwrap()
            .appearance_workspace
            .workshop
            .project
            .id
            == project.id)?,
        "shell CSS project did not reopen"
    );
    event(
        h,
        Event::WorkshopReplaceProject(Box::new(project.clone())),
        cx,
    )
    .await?;
    anyhow::ensure!(
        h.update(cx, |app, _, _| app
            .shared
            .lock()
            .unwrap()
            .appearance_workspace
            .workshop
            .project
            .base
            .css
            == project.base.css)?,
        "shell CSS edit was not adopted"
    );
    event(h, Event::WorkshopApply, cx).await?;
    let applied = rt
        .app()
        .paths()
        .data_dir
        .join("theme-workshop/projects")
        .join(format!("{}.applied.json", project.id));
    let persisted: WorkshopProject = serde_json::from_slice(&fs::read(&applied)?)?;
    anyhow::ensure!(
        persisted.base.css == project.base.css && persisted.css == project.css,
        "shell CSS applied snapshot differs from the edited project"
    );
    h.update(cx, |app, _, cx| app.set_active_tool(None, cx))?;
    Box::pin(mode(h, rt, "standard", cx)).await?;
    Box::pin(show_menu(h, cx)).await
}
async fn mode(h: H, rt: &TwilightRuntime, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    rt.app().update_settings(|s| {
        s.player_bar = Some(json!({"mode":value,"modeSource":"user","visibility":"visible"}))
    })?;
    h.update(cx, |app, _, cx| {
        app.shared
            .lock()
            .unwrap()
            .live_bar
            .update(cx, |bar, _| bar.reload());
        app.sync_shell_chrome(cx);
        cx.notify();
    })?;
    frames(h, cx).await
}
fn pixels(out: &Path, name: &str, color: [u8; 3]) -> anyhow::Result<usize> {
    Ok(image::open(out.join(format!("gpui-{name}.png")))?
        .to_rgba8()
        .pixels()
        .filter(|p| p.0[..3] == color)
        .count())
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
        let result=async {
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_SHELL_CSS_INPUT")?);
            let data:serde_json::Value=serde_json::from_slice(&fs::read(&input)?)?;
            let hwnd=h.update(cx,|_,w,_|crate::capture::extract_window_hwnd(w).unwrap().0 as usize)?;
            cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(hwnd,1264,727)}).await?;
            h.update(cx,|app,_,cx|app.set_active_tool(None,cx))?;
            frames(h,cx).await?;
            if !h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)? {
                h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu)))?;
                frames(h,cx).await?;
            }
            mode(h,&rt,"standard",cx).await?;
            mouse(h,None,cx)?;frames(h,cx).await?;
            let mut records=vec![capture(h,&out,"default-standard",cx)?];
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            settle(h,cx).await?;
            Box::pin(action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx)).await?;
            let mut project=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
            project.base.structured=None;project.base.editor=None;project.base.variables.clear();
            project.tokens.dark.clear();project.tokens.pure_white.clear();project.layers=None;project.css.clear();
            project.base.css=data["normal"].as_str().unwrap().into();
            Box::pin(apply(h,&rt,project.clone(),cx)).await?;
            records.push(capture(h,&out,"normal-specificity",cx)?);
            anyhow::ensure!(pixels(&out,"normal-specificity",[255,0,0])?==0 && pixels(&out,"normal-specificity",[0,255,0])?==0,"low specificity CSS replaced scoped shell defaults");
            project.base.css=data["custom"].as_str().unwrap().into();
            Box::pin(apply(h,&rt,project.clone(),cx)).await?;
            records.push(capture(h,&out,"custom-standard",cx)?);
            anyhow::ensure!(pixels(&out,"custom-standard",[32,56,75])?>20000,"navigation CSS computed without painting");
            anyhow::ensure!(pixels(&out,"custom-standard",[50,66,85])?>10000,"player CSS computed without painting");
            mouse(h,Some("nav-group-streaming"),cx)?;frames(h,cx).await?;
            records.push(capture(h,&out,"navigation-hover",cx)?);
            anyhow::ensure!(pixels(&out,"navigation-hover",[113,82,163])?>1000,"navigation hover did not paint");
            click(h,"nav-group-streaming",cx)?;mouse(h,None,cx)?;frames(h,cx).await?;
            records.push(capture(h,&out,"navigation-selected",cx)?);
            anyhow::ensure!(h.update(cx,|app,_,cx|app.shell.read(cx).model.expanded_groups.iter().any(|s|s=="streaming"))?,"real navigation click did not expand group");
            click(h,"nav-group-streaming",cx)?;mouse(h,None,cx)?;frames(h,cx).await?;
            for name in ["mini","compact"] {
                mode(h,&rt,name,cx).await?;
                records.push(capture(h,&out,&format!("custom-{name}"),cx)?);
                anyhow::ensure!(if name=="mini" {pixels(&out,"custom-mini",[130,83,43])?==0} else {pixels(&out,"custom-compact",[130,83,43])?>100}, "play button CSS applied to the wrong presentation mode");
            }
            mode(h,&rt,"standard",cx).await?;
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            settle(h,cx).await?;
            Box::pin(action(h,AppEvent::AppearancePreset(format!("workshop:{}",project.id)),cx)).await?;
            event(h,Event::WorkshopUninstall,cx).await?;
            h.update(cx,|app,_,cx|app.set_active_tool(None,cx))?;
            Box::pin(show_menu(h,cx)).await?;
            records.push(capture(h,&out,"restored",cx)?);
            anyhow::ensure!(pixels(&out,"restored",[32,56,75])?==0 && pixels(&out,"restored",[50,66,85])?==0,"uninstall retained shell CSS");
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"input":input,"records":records,"applied":true,"uninstalled":true,"navigationClick":true}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=shot(h,&out,"failure-shell-css",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
