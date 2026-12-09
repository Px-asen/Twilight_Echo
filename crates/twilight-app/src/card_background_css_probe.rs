//! Original saved color/image longhands through the real Workshop preview.
use super::*;
use appearance_controller::Event;
use twilight_theme::{ThemeTone, WorkshopProject};

type F<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + 'a>>;
fn event(h: H, event: Event, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(action(h, AppEvent::AppearanceDomainEvent(event), cx))
}
fn stable(h: H, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(async move {
        for _ in 0..80 {
            Box::pin(super::frame(h, cx)).await?;
            let ready = h.update(cx, |_, _, cx| {
                cx.global::<twilight_ui::audit::NativeUiAudit>()
                    .elements
                    .iter()
                    .any(|(k, v)| {
                        k.starts_with("appearance-workshop-captured-")
                            && v.first().is_some_and(|r| r[2] == r[3])
                    })
            })?;
            if ready {
                for _ in 0..5 {
                    Box::pin(super::frame(h, cx)).await?;
                }
                return Ok(());
            }
        }
        anyhow::bail!("card background preview did not settle")
    })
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
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_CARD_BACKGROUND_CASES")?);
            let cases:Vec<serde_json::Value>=serde_json::from_slice(&fs::read(&input)?)?;
            h.update(cx,|app,_,cx| {app.shared.lock().unwrap().draft_bar.update(cx,|b,_|b.reload());app.set_active_tool(Some(TitleBarTool::Appearance),cx);})?;
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            cx.background_executor().spawn(async move {super::super::settings_navigation_probe::size_hidden(hwnd,1264,727)}).await?;
            Box::pin(super::settle(h,cx)).await?;
            Box::pin(action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx)).await?;
            let mut records=Vec::new();
            for item in &cases {
                let name=item["name"].as_str().ok_or_else(||anyhow::anyhow!("case name missing"))?;
                let project:WorkshopProject=serde_json::from_value(item["project"].clone())?;
                event(h,Event::WorkshopImported(Ok(project.clone())),cx).await?;
                Box::pin(action(h,AppEvent::AppearanceTone(ThemeTone::PureWhite),cx)).await?;
                event(h,Event::WorkshopSelectSurface(twilight_theme::WorkshopSurface::LocalHome),cx).await?;
                event(h,Event::WorkshopTool(None),cx).await?;
                event(h,Event::WorkshopCanvasEditing(true),cx).await?;
                Box::pin(action(h,AppEvent::AppearancePart(twilight_ui::workspaces::appearance_workspace::AppearancePartId::Card),cx)).await?;
                stable(h,cx).await?;
                let generation=h.update(cx,|app,_,_|app.appearance_domain.workshop_save_generation)?;
                event(h,Event::WorkshopSaveDraft(generation),cx).await?;
                let adopted=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
                anyhow::ensure!(adopted.css==project.css && adopted.values==project.values && adopted.base.css==project.base.css,"{name}: input mismatch");
                let file=rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{}.json",adopted.id));
                let stored:WorkshopProject=serde_json::from_slice(&fs::read(file)?)?;
                anyhow::ensure!(stored.css==project.css && stored.values==project.values,"{name}: saved longhands mismatch");
                shot(h,&out,name,cx)?;
                let computed=cx.update(|cx|cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock().get("feature-card").cloned()).ok_or_else(||anyhow::anyhow!("feature-card style absent"))?;
                let evidence=json!({"name":name,"properties":computed.properties,"background":format!("{:?}",computed.patch.background),"layers":format!("{:?}",computed.patch.background_layers),"unsupported":computed.patch.unsupported_values,"savedProject":stored});
                fs::write(out.join(format!("{name}-computed.json")),serde_json::to_vec_pretty(&evidence)?)?;
                records.push(evidence);
            }
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"originalCases":input,"savedReadback":true,"records":records}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=shot(h,&out,"failure-card-background",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
