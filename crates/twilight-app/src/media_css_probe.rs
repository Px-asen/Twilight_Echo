//! Original saved media CSS through source-sized previews and live root resizing.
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
        anyhow::bail!("media preview {width} did not settle")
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
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_MEDIA_CASES")?);
            let fixture:serde_json::Value=serde_json::from_slice(&fs::read(&input)?)?;
            let cases=fixture["cases"].as_array().ok_or_else(||anyhow::anyhow!("media cases missing"))?;
            let roots=fixture["rootCases"].as_array().ok_or_else(||anyhow::anyhow!("root cases missing"))?;
            h.update(cx,|app,_,cx| {app.shared.lock().unwrap().draft_bar.update(cx,|b,_|b.reload());app.set_active_tool(Some(TitleBarTool::Appearance),cx);})?;
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            cx.background_executor().spawn(async move {super::super::settings_navigation_probe::size_hidden(hwnd,1264,727)}).await?;
            Box::pin(super::settle(h,cx)).await?;
            Box::pin(action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx)).await?;
            let mut records=Vec::new();
            let mut loaded_css=String::new();
            for item in cases {
                let name=item["name"].as_str().ok_or_else(||anyhow::anyhow!("media case name missing"))?;
                let width=item["width"].as_u64().unwrap() as u16;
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
                event(h,Event::WorkshopWidth(width),cx).await?;
                stable(h,width,cx).await?;
                let generation=h.update(cx,|app,_,_|app.appearance_domain.workshop_save_generation)?;
                event(h,Event::WorkshopSaveDraft(generation),cx).await?;
                let adopted=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
                anyhow::ensure!(adopted.css==project.css && adopted.values==project.values && adopted.base.css==project.base.css,"{name}: input mismatch");
                let file=rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{}.json",adopted.id));
                let stored:WorkshopProject=serde_json::from_slice(&fs::read(file)?)?;
                anyhow::ensure!(stored.css==project.css && stored.values==project.values,"{name}: saved media mismatch");
                shot(h,&out,name,cx)?;
                let computed=cx.update(|cx|cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock().get("feature-card").cloned()).ok_or_else(||anyhow::anyhow!("feature-card style absent"))?;
                let expected=match width {640=>[238,113,135,255],1600=>[90,181,203,255],_=>[237,245,245,255]};
                anyhow::ensure!(computed.patch.background==Some(twilight_theme::native_style::Color::Rgba(expected)),"{name}: media color {:?}, expected {expected:?}",computed.patch.background);
                let viewport=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("appearance-native-viewport").cloned());
                let context_color=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("appearance-media-context-color").and_then(|values|values.first()).copied()).ok_or_else(||anyhow::anyhow!("media context color missing"))?;
                if name.starts_with("logic-") {
                    anyhow::ensure!((0..3).all(|i|(context_color[i]*255.-expected[i] as f32).abs()<0.6),"{name}: editor mask used stale media root {context_color:?}");
                }
                records.push(json!({"name":name,"viewport":viewport,"contextColor":context_color,"properties":computed.properties,"background":format!("{:?}",computed.patch.background),"variables":computed.variables,"savedProject":stored}));
            }
            event(h,Event::WorkshopToggleLivePreview(true),cx).await?;
            let mut root_records=Vec::new();
            for item in roots {
                let name=item["name"].as_str().unwrap();let width=item["width"].as_i64().unwrap() as i32;let height=item["height"].as_i64().unwrap() as i32;
                cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(hwnd,width,height)}).await?;
                for _ in 0..8 {Box::pin(super::frame(h,cx)).await?;}
                shot(h,&out,name,cx)?;
                let state=h.update(cx,|app,w,cx|{
                    let theme=ActiveThemeState::for_window(w,cx).unwrap();
                    let global=cx.global::<ActiveThemeState>();
                    json!({"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"rootToken":theme.runtime.tokens.get("surface.app"),"navigation":theme.runtime.tokens.get("navigation.surface"),"tone":theme.tone,"trial":app.shared.lock().unwrap().appearance_workspace.workshop_live_preview,"globalWorkshop":global.workshop_runtime.is_some(),"paletteApp":format!("{:?}",theme.palette.app_bg)})
                })?;
                anyhow::ensure!(state["viewport"]==json!([width as f32,height as f32]),"{name}: viewport mismatch {state}");
                anyhow::ensure!(state["rootToken"]==item["color"] && state["navigation"]==item["color"],"{name}: root media cascade mismatch {state}");
                anyhow::ensure!(state["trial"]==true && state["globalWorkshop"]==false,"{name}: trial window isolation mismatch {state}");
                fs::write(out.join(format!("{name}-computed.json")),serde_json::to_vec_pretty(&state)?)?;
                root_records.push(json!({"name":name,"state":state}));
            }
            event(h,Event::WorkshopToggleLivePreview(false),cx).await?;
            let restored=h.update(cx,|_,w,cx|ActiveThemeState::for_window(w,cx).is_some_and(|t|t.workshop_runtime.is_none()))?;
            anyhow::ensure!(restored,"exiting trial kept media theme active");
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"originalCases":input,"savedReadback":true,"records":records,"roots":root_records,"restored":restored}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=shot(h,&out,"failure-media",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
