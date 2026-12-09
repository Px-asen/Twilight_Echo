//! The original compiler's background cases applied through the real Workshop.
use super::*;
use appearance_controller::Event;
use twilight_theme::{ThemeTone, WorkshopProject};
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

type F<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + 'a>>;
fn event(h: H, event: Event, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(action(h, AppEvent::AppearanceDomainEvent(event), cx))
}
fn frame(h: H, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(super::frame(h, cx))
}
fn settle(h: H, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(super::settle(h, cx))
}

fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    shot(h, out, name, cx)?;
    let actual = cx
        .update(|cx| {
            cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>()
                .0
                .lock()
                .get("main-content")
                .cloned()
        })
        .ok_or_else(|| anyhow::anyhow!("production main-content did not resolve CSS"))?;
    let evidence = json!({"name":name,"properties":actual.properties,"layers":format!("{:?}",actual.patch.background_layers),"unsupported":actual.patch.unsupported_values});
    fs::write(
        out.join(format!("{name}-computed.json")),
        serde_json::to_vec_pretty(&evidence)?,
    )?;
    Ok(evidence)
}

pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move |cx| {
        let result=async {
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_BACKGROUND_CASES")?);
            let cases:Vec<serde_json::Value>=serde_json::from_slice(&fs::read(&input)?)?;
            h.update(cx,|app,_,cx| {app.shared.lock().unwrap().draft_bar.update(cx,|b,_|b.reload());app.set_active_tool(Some(TitleBarTool::Appearance),cx);})?;
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            cx.background_executor().spawn(async move {super::super::settings_navigation_probe::size_hidden(hwnd,1264,727)}).await?;
            settle(h,cx).await?;
            let mut records=Vec::new();let mut last_id=String::new();
            for (index,item) in cases.iter().enumerate() {
                let name=item["name"].as_str().ok_or_else(||anyhow::anyhow!("case name missing"))?;
                let tone=if item["tone"]=="dark" {ThemeTone::Dark}else{ThemeTone::PureWhite};
                let project:WorkshopProject=serde_json::from_value(item["project"].clone())?;
                h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
                settle(h,cx).await?;
                Box::pin(action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx)).await?;
                // Import owns new IDs; ReplaceProject deliberately accepts only
                // the currently open identity and must not be used as an import.
                event(h,Event::WorkshopImported(Ok(project.clone())),cx).await?;
                let adopted=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
                anyhow::ensure!(adopted.css==project.css && adopted.values==project.values && adopted.base.css==project.base.css,"{name}: project import did not adopt the original compiler input");
                last_id=adopted.id.clone();
                Box::pin(action(h,AppEvent::AppearanceTone(tone),cx)).await?;
                event(h,Event::WorkshopSelectSurface(twilight_theme::WorkshopSurface::LocalHome),cx).await?;
                event(h,Event::WorkshopTool(None),cx).await?;
                event(h,Event::WorkshopCanvasEditing(false),cx).await?;
                frame(h,cx).await?;
                if index==1 {shot(h,&out,"preview-wallpaper-cover-wash55",cx)?;}
                event(h,Event::WorkshopApply,cx).await?;
                event(h,Event::SettingsCommand(AppearanceSettingsCommand::SetThemeMode(if tone==ThemeTone::Dark {"dark"}else{"pureWhite"}.into())),cx).await?;
                h.update(cx,|app,_,cx| {app.set_active_tool(None,cx);cx.notify();})?;
                frame(h,cx).await?;frame(h,cx).await?;
                let actual_tone=cx.update(|cx|cx.global::<ActiveThemeState>().tone);
                anyhow::ensure!(actual_tone==tone,"wrong production tone for {name}: {actual_tone:?}");
                records.push(capture(h,&out,&format!("native-{name}"),cx)?);
                let stored=rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{}.applied.json",adopted.id));
                let stored:WorkshopProject=serde_json::from_slice(&fs::read(&stored).map_err(|error|anyhow::anyhow!("{name}: applied snapshot {}: {error}",stored.display()))?)?;
                anyhow::ensure!(stored.css==project.css && stored.values==project.values,"applied background values changed");
            }
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;settle(h,cx).await?;
            Box::pin(action(h,AppEvent::AppearancePreset(format!("workshop:{last_id}")),cx)).await?;
            event(h,Event::WorkshopUninstall,cx).await?;
            h.update(cx,|app,_,cx|app.set_active_tool(None,cx))?;frame(h,cx).await?;frame(h,cx).await?;
            shot(h,&out,"native-uninstalled",cx)?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"originalCases":input,"records":records,"appliedReadback":true,"uninstalled":true}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err() {let _=shot(h,&out,"failure-background",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
