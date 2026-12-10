//! Saved original container projects through real source-sized native previews.
use super::*;
use appearance_controller::Event;
use twilight_theme::{ThemeTone, WorkshopProject};

type F<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + 'a>>;
fn event(h: H, event: Event, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(action(h, AppEvent::AppearanceDomainEvent(event), cx))
}
fn stable(h: H, width: u16, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(async move {
        for _ in 0..100 {
            Box::pin(super::frame(h, cx)).await?;
            let ready = h.update(cx, |_, _, cx| {
                let marks = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
                marks
                    .get("appearance-native-viewport")
                    .and_then(|v| v.first())
                    .is_some_and(|v| v[0] == width as f32 && v[1] == 760.)
                    && marks.iter().any(|(k, v)| {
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
        anyhow::bail!("container preview {width} did not settle")
    })
}
fn check_color(
    name: &str,
    actual: Option<twilight_theme::native_style::Color>,
    expected: Option<&str>,
) -> anyhow::Result<()> {
    if let Some(expected) = expected {
        anyhow::ensure!(
            actual == twilight_theme::native_style::Color::parse(expected),
            "{name}: actual {actual:?}, expected {expected}"
        );
    }
    Ok(())
}
fn root_record(h: H, name: &str, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    h.update(cx,|app,w,cx|{
        let audit=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>();
        let container=audit.for_window(w,"home-inner").ok_or_else(||anyhow::anyhow!("{name}: main-window container audit absent"))?;
        let card=audit.for_window(w,"feature-card").ok_or_else(||anyhow::anyhow!("{name}: main-window card audit absent"))?;
        let content=container.content_size.ok_or_else(||anyhow::anyhow!("{name}: main-window content size absent"))?;
        anyhow::ensure!(content.width<1200.,"{name}: max-width/padding trap violated: {}",content.width);
        let expected=if content.width<=800.{"#ee7187"}else if content.width>=1180.{"#5ab5cb"}else{"#edf5f5"};
        check_color(name,card.patch.background,Some(expected))?;
        Ok(json!({"name":name,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"contentSize":[content.width,content.height],"background":expected,"menuOpen":app.shell.read(cx).model.menu_open,"window":format!("{:?}",w.window_handle().window_id()),"layoutPass":w.layout_pass()}))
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
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_CONTAINER_CASES")?);
            let fixture:serde_json::Value=serde_json::from_slice(&fs::read(&input)?)?;
            let cases=fixture.as_array().ok_or_else(||anyhow::anyhow!("container cases missing"))?;
            h.update(cx,|app,_,cx|{app.shared.lock().unwrap().draft_bar.update(cx,|b,_|b.reload());app.set_active_tool(Some(TitleBarTool::Appearance),cx);})?;
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(hwnd,1264,727)}).await?;
            Box::pin(super::settle(h,cx)).await?;
            Box::pin(action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx)).await?;
            let mut records=Vec::new();let mut loaded_css=String::new();
            for item in cases {
                let name=item["name"].as_str().unwrap();let width=item["width"].as_u64().unwrap() as u16;
                let project:WorkshopProject=serde_json::from_value(item["project"].clone())?;
                if loaded_css!=project.css {
                    event(h,Event::WorkshopImported(Ok(project.clone())),cx).await?;
                    Box::pin(action(h,AppEvent::AppearanceTone(ThemeTone::PureWhite),cx)).await?;
                    event(h,Event::WorkshopSelectSurface(twilight_theme::WorkshopSurface::LocalHome),cx).await?;
                    event(h,Event::WorkshopTool(None),cx).await?;
                    event(h,Event::WorkshopCanvasEditing(true),cx).await?;
                    Box::pin(action(h,AppEvent::AppearancePart(twilight_ui::workspaces::appearance_workspace::AppearancePartId::Card),cx)).await?;
                    loaded_css=project.css.clone();
                }
                event(h,Event::WorkshopWidth(width),cx).await?;stable(h,width,cx).await?;
                let generation=h.update(cx,|app,_,_|app.appearance_domain.workshop_save_generation)?;
                event(h,Event::WorkshopSaveDraft(generation),cx).await?;
                let adopted=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
                anyhow::ensure!(adopted.css==project.css && adopted.base.css==project.base.css && adopted.values==project.values,"{name}: adopted project changed");
                let stored:WorkshopProject=serde_json::from_slice(&fs::read(rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{}.json",adopted.id)))?)?;
                anyhow::ensure!(stored.css==project.css && stored.values==project.values,"{name}: saved project mismatch");
                shot(h,&out,name,cx)?;
                let (container,card,title)=cx.update(|cx|{
                    let styles=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
                    (styles.get("home-inner").cloned(),styles.get("feature-card").cloned(),styles.get("hero-title").cloned())
                });
                let container=container.ok_or_else(||anyhow::anyhow!("{name}: home-inner style absent"))?;
                let source_root=item["computed"]["rootFont"].as_str().unwrap().trim_end_matches("px").parse::<f32>()?;
                anyhow::ensure!((container.root_font_px-source_root).abs()<0.01,"{name}: root font {} differs from source {source_root}",container.root_font_px);
                let card=card.ok_or_else(||anyhow::anyhow!("{name}: card style absent"))?;
                check_color(name,card.patch.background,item["card"].as_str())?;
                if item["title"].is_string() || item["titleBackground"].is_string() {
                    let title=title.as_ref().ok_or_else(||anyhow::anyhow!("{name}: title style absent"))?;
                    check_color(name,title.patch.color,item["title"].as_str())?;
                    check_color(name,title.patch.background,item["titleBackground"].as_str())?;
                }
                if name=="content-1600" || name=="inline-axis-no-height" {
                    check_color(name,card.patch.border_colors[0],Some("#9560d0"))?;
                }
                let content=container.content_size.ok_or_else(||anyhow::anyhow!("{name}: real content size absent"))?;
                let source=&item["computed"]["container"];
                let source_content=|axis:usize,sides:[usize;2]|->f64{
                    let px=|v:&serde_json::Value|v.as_str().unwrap().trim_end_matches("px").parse::<f64>().unwrap();
                    source["rect"][axis+2].as_f64().unwrap()-sides.iter().map(|s|px(&source["padding"][*s])+px(&source["borderWidths"][*s])).sum::<f64>()
                };
                anyhow::ensure!((content.width as f64-source_content(0,[1,3])).abs()<1.1,"{name}: actual content width {} differs from original {}",content.width,source_content(0,[1,3]));
                if name=="size-height" {anyhow::ensure!((content.height as f64-source_content(1,[0,2])).abs()<0.01,"{name}: content height {} differs",content.height);}
                if name=="nearest-and-self" || name=="nested-containers" {
                    anyhow::ensure!(card.content_size.is_some_and(|s|(s.width-598.).abs()<0.01),"{name}: card content includes native inner padding: {:?}",card.content_size);
                    anyhow::ensure!(title.as_ref().is_some_and(|t|(t.font_px-26.).abs()<0.01),"{name}: title cqi did not follow nearest card container");
                }
                records.push(json!({"name":name,"source":item["computed"],"container":{"contentSize":[content.width,content.height],"properties":container.properties,"font":container.font_px,"rootFont":container.root_font_px,"descriptor":format!("{:?}",container.container)},"card":{"contentSize":card.content_size.map(|s|[s.width,s.height]),"properties":card.properties,"background":format!("{:?}",card.patch.background)},"title":title.map(|t|t.properties.clone()),"savedReadback":true}));
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"originalCases":input,"records":records}))?)?;
            }
            // Use the same first project for window resizing and the real
            // sidebar action. Audits are selected by WindowId, never whichever
            // preview happened to render last.
            let root_project:WorkshopProject=serde_json::from_value(cases[0]["project"].clone())?;
            event(h,Event::WorkshopImported(Ok(root_project)),cx).await?;
            event(h,Event::WorkshopToggleLivePreview(true),cx).await?;
            let isolated=h.update(cx,|_,w,cx|ActiveThemeState::for_window(w,cx).is_some_and(|t|t.workshop_runtime.is_some()) && cx.global::<ActiveThemeState>().workshop_runtime.is_none())?;
            anyhow::ensure!(isolated,"container trial leaked to global theme");
            event(h,Event::WorkshopToggleLivePreview(false),cx).await?;
            let restored=h.update(cx,|_,w,cx|ActiveThemeState::for_window(w,cx).is_some_and(|t|t.workshop_runtime.is_none()))?;
            anyhow::ensure!(restored,"container trial did not restore");
            // Trial belongs to the editor session. Apply into this isolated
            // profile before leaving it through the real navigation action.
            event(h,Event::WorkshopApply,cx).await?;
            h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::SelectPage("local-home".into()))))?;
            for _ in 0..3 {Box::pin(super::frame(h,cx)).await?;}
            anyhow::ensure!(h.update(cx,|app,_,cx|app.shell.read(cx).model.active_tool.is_none())?,"applied container project did not navigate home");
            let menu_open=h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)?;
            if menu_open {h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu)))?;Box::pin(super::frame(h,cx)).await?;}
            let mut roots=Vec::new();
            for (name,width) in [("root-760",760),("root-1600",1600),("root-1080",1080)] {
                cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(hwnd,width,760)}).await?;
                for _ in 0..3 {Box::pin(super::frame(h,cx)).await?;}
                shot(h,&out,name,cx)?;
                let record=root_record(h,name,cx)?;
                anyhow::ensure!(record["viewport"]==json!([width as f32,760.]),"{name}: native viewport did not resize");
                roots.push(record);
            }
            h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu)))?;
            for _ in 0..3 {Box::pin(super::frame(h,cx)).await?;}
            shot(h,&out,"root-1080-sidebar",cx)?;
            let open=root_record(h,"root-1080-sidebar",cx)?;
            anyhow::ensure!(open["menuOpen"]==true,"sidebar action did not open");roots.push(open);
            h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu)))?;
            for _ in 0..3 {Box::pin(super::frame(h,cx)).await?;}
            shot(h,&out,"root-1080-closed",cx)?;
            let closed=root_record(h,"root-1080-closed",cx)?;
            anyhow::ensure!(closed["menuOpen"]==false && closed["contentSize"]==roots[2]["contentSize"],"sidebar close did not restore the measured content box");roots.push(closed);
            cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(hwnd,760,760)}).await?;
            for _ in 0..3 {Box::pin(super::frame(h,cx)).await?;}
            shot(h,&out,"root-760-return",cx)?;
            let repeated=root_record(h,"root-760-return",cx)?;
            anyhow::ensure!(repeated["contentSize"]==roots[0]["contentSize"] && repeated["background"]==roots[0]["background"],"repeat viewport reused stale layout state");roots.push(repeated);
            h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::AppearanceDomainEvent(Event::WorkshopUninstall)))?;
            for _ in 0..3 {Box::pin(super::frame(h,cx)).await?;}
            anyhow::ensure!(h.update(cx,|_,w,cx|ActiveThemeState::for_window(w,cx).is_some_and(|t|t.workshop_runtime.is_none()))?,"isolated applied theme did not uninstall");
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"originalCases":input,"records":records,"roots":roots,"trialIsolation":isolated,"restored":restored}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=shot(h,&out,"failure-container",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
