//! Real settings controls, frozen source, and authored input CSS on a private desktop.
use super::*;
use gpui::*;
use serde_json::{Value,json};
use std::path::Path;
use super::lyrics_settings_probe::{click,frame};
type H=WindowHandle<TwilightDesktopApp>;

fn shot(h:H,out:&Path,name:&str,c:&mut AsyncApp)->anyhow::Result<Value>{
    let value=h.update(c,|a,_,c|json!({"metadata":a.shared.lock().unwrap().settings_workspace.music_metadata,"rects":c.global::<twilight_ui::audit::NativeUiAudit>().elements}))?;
    fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&value)?)?;
    c.update_window(h.into(),|_,w,c|{w.draw(c).clear(c);w.render_to_image()?.save(out.join(format!("{name}.png")))?;Ok::<_,anyhow::Error>(())})??;
    Ok(value)
}
async fn press(h:H,id:&str,c:&mut AsyncApp)->anyhow::Result<()> {
    for _ in 0..30 {
        frame(h,c).await?;
        let rect=c.update(|c|c.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|v|v.first()).copied()).ok_or_else(||anyhow::anyhow!("missing {id}"))?;
        let y=rect[1]+rect[3]/2.;
        if (65.0..740.).contains(&y){click(h,id,c)?;frame(h,c).await?;return Ok(());}
        c.update_window(h.into(),|_,w,c|{w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position:point(px(850.),px(420.)),delta:ScrollDelta::Pixels(point(px(0.),px(if y<65.{260.}else{-260.}))),..Default::default()}),c);})?;
    }
    anyhow::bail!("cannot reveal {id}")
}
async fn action(h:H,event:AppEvent,c:&mut AsyncApp)->anyhow::Result<()> {
    h.update(c,|a,_,_|push_event(&a.event_queue,event))?;
    frame(h,c).await
}
async fn workshop(h:H,c:&mut AsyncApp)->anyhow::Result<()> {
    h.update(c,|a,_,c|a.set_active_tool(Some(TitleBarTool::Appearance),c))?;
    action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),c).await
}
async fn apply_workshop(h:H,c:&mut AsyncApp)->anyhow::Result<()> {
    anyhow::ensure!(h.update(c,|a,_,_|a.shared.lock().unwrap().appearance_workspace.active_tab==AppearanceWorkspaceTab::Workshop)?,"probe must open Workshop before editing its project");
    action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopApply),c).await?;
    for _ in 0..80 {
        frame(h,c).await?;
        if !h.update(c,|a,_,_|a.workshop_package_pending())? {
            let error=h.update(c,|a,_,_|a.shared.lock().unwrap().appearance_workspace.source_error.clone())?;
            anyhow::ensure!(error.is_empty(),"workshop install: {error}");
            frame(h,c).await?;
            return Ok(());
        }
    }
    anyhow::bail!("workshop package did not finish installing")
}
async fn settings(h:H,c:&mut AsyncApp)->anyhow::Result<()> {
    h.update(c,|a,_,c| {a.set_active_tool(Some(TitleBarTool::Settings),c);a.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::Library;})?;
    action(h,AppEvent::MusicMetadata(MusicMetadataCommand::ToggleOpen),c).await
}
fn pixels(out:&Path,name:&str,color:[u8;3])->anyhow::Result<usize>{Ok(image::open(out.join(format!("{name}.png")))?.to_rgba8().pixels().filter(|p|p.0[..3]==color).count())}
fn input_typography(c:&mut AsyncApp)->anyhow::Result<Value>{
    let value=c.update(|c|c.global::<twilight_ui::audit::NativeUiAudit>().values.iter()
        .find(|(id,_)|id.contains("settings") && id.ends_with("search-typography")).map(|(_,v)|v.clone()))
        .ok_or_else(||anyhow::anyhow!("search typography audit"))?;
    Ok(serde_json::from_str(&value)?)
}

pub(super) fn start(h:H,rt:Arc<TwilightRuntime>,out:PathBuf,done:Arc<Mutex<Option<anyhow::Result<()>>>>,cx:&mut App){
    cx.spawn(async move|c|{
        let result=async {
            let runtime=rt.clone();c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{runtime.initialize_async().await})).await??;
            rt.choose_metadata_setup(false).await?;
            super::navigation_motion_probe::resize(h,1264.,850.,c).await?;
            settings(h,c).await?;
            for _ in 0..20 {frame(h,c).await?;if h.update(c,|a,_,_|a.shared.lock().unwrap().settings_workspace.music_metadata.can_complete_legacy)?{break;}}
            press(h,"metadata-complete-offline",c).await?;
            press(h,"metadata-offline-cancel",c).await?;
            anyhow::ensure!(rt.app().db().read(|db|Ok(db.query_row("SELECT count(*) FROM catalog_pending",[],|r|r.get::<_,i64>(0))?))?>0,"cancel changed catalog");
            press(h,"metadata-complete-offline",c).await?;shot(h,&out,"offline-confirm",c)?;
            press(h,"metadata-offline-confirm",c).await?;
            for _ in 0..80 {frame(h,c).await?;if h.update(c,|a,_,_|{let s=a.shared.lock().unwrap();let m=&s.settings_workspace.music_metadata;!m.rereading_legacy && !m.policy_loading && m.source_blocker.is_empty()})?{break;}}
            let finished=shot(h,&out,"offline-completed",c)?;
            anyhow::ensure!(finished["metadata"]["offlineMessage"].as_str().unwrap_or("").starts_with("离线迁移完成"),"completion {finished}");
            anyhow::ensure!(finished["metadata"]["sourceBlocker"]=="","barrier remains {finished}");
            super::navigation_motion_probe::resize(h,1480.,850.,c).await?;
            h.update(c,|a,_,_|a.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::General)?;
            // Install a real workshop package, then exercise the real settings input.
            workshop(h,c).await?;
            let mut project=h.update(c,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
            project.base.css="input::placeholder{color:#ae1267}".into();
            project.base.structured=None;project.base.editor=None;project.base.variables.clear();project.css.clear();project.layers=None;
            action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopReplaceProject(Box::new(project.clone()))),c).await?;
            apply_workshop(h,c).await?;
            h.update(c,|a,_,c|a.set_active_tool(Some(TitleBarTool::Settings),c))?;frame(h,c).await?;
            shot(h,&out,"input-low-specificity",c)?;
            anyhow::ensure!(pixels(&out,"input-low-specificity",[174,18,103])?==0,"generic placeholder overrode original search rule");
            workshop(h,c).await?;
            project=h.update(c,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
            project.base.css=".settings-search-box.settings-nav-search{min-height:64px;max-width:160px}".into();
            action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopReplaceProject(Box::new(project))),c).await?;
            apply_workshop(h,c).await?;
            h.update(c,|a,_,c|a.set_active_tool(Some(TitleBarTool::Settings),c))?;frame(h,c).await?;
            let layout=shot(h,&out,"input-layout",c)?;
            let rect=&layout["rects"]["settings-search-input"][0];
            anyhow::ensure!((rect[1].as_f64().unwrap()-88.).abs()<1. && (rect[2].as_f64().unwrap()-160.).abs()<1. && (rect[3].as_f64().unwrap()-64.).abs()<1.,"authored constraints or centered navigation differ from original: {rect}");
            workshop(h,c).await?;
            project=h.update(c,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
            project.base.css="#settings-search-input{color:#7140af;caret-color:#c24f13;font-variant-numeric:tabular-nums;font-feature-settings:'ss01' 1}#settings-search-input::placeholder{color:#ae1267}#settings-search-input:focus::placeholder{color:#175c91}input::selection{color:#ffffff;background:#2d6a4f}".into();
            let typography_project_id=project.id.clone();
            action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopReplaceProject(Box::new(project))),c).await?;
            apply_workshop(h,c).await?;
            h.update(c,|a,_,c|a.set_active_tool(Some(TitleBarTool::Settings),c))?;frame(h,c).await?;
            shot(h,&out,"input-placeholder",c)?;
            anyhow::ensure!(pixels(&out,"input-placeholder",[174,18,103])?>5,"placeholder author color absent");
            press(h,"settings-search-input",c).await?;shot(h,&out,"input-focus",c)?;
            anyhow::ensure!(pixels(&out,"input-focus",[23,92,145])?>5,"focused placeholder author color absent");
            anyhow::ensure!(pixels(&out,"input-focus",[194,79,19])?>5,"authored caret color absent");
            let typography=input_typography(c)?;
            anyhow::ensure!(typography["features"].as_array().unwrap().contains(&json!(["tnum",1])),"font variant did not reach input shaping: {typography}");
            anyhow::ensure!(typography["features"].as_array().unwrap().contains(&json!(["ss01",1])),"explicit font feature did not reach input shaping: {typography}");
            anyhow::ensure!((typography["ones"].as_f64().unwrap()-typography["eights"].as_f64().unwrap()).abs()<0.01,"tabular digits have unequal widths: {typography}");
            fs::write(out.join("typography-tabular.json"),serde_json::to_vec_pretty(&typography)?)?;
            // In the narrow sidebar the result popup's shadow overlaps the input.
            // Use its original wide layout so the color sample observes exposed selection paint.
            super::navigation_motion_probe::resize(h,1480.,850.,c).await?;
            frame(h,c).await?;
            c.update_window(h.into(),|_,w,c|{
                let editor=c.global::<twilight_ui::audit::NativeUiAudit>().text_inputs.iter().find_map(|(id,v)|(id.contains("settings")&&id.ends_with("search")).then(||v.upgrade()).flatten()).ok_or_else(||anyhow::anyhow!("search editor"))?;
                editor.update(c,|e,c|e.replace_text_in_range(Some(0..0),"离线迁移 CSS 42",w,c));
                Ok::<_,anyhow::Error>(())
            })??;
            frame(h,c).await?;let text_shot=shot(h,&out,"input-text",c)?;
            let popup=&text_shot["rects"]["settings-search-popup"][0];
            anyhow::ensure!((popup[2].as_f64().unwrap()-137.28125).abs()<1. && (popup[3].as_f64().unwrap()-37.3333).abs()<1.,"empty search differs from source: {popup}");
            anyhow::ensure!(pixels(&out,"input-text",[113,64,175])?>5,"input author foreground absent");
            c.update_window(h.into(),|_,w,c|{
                let editor=c.global::<twilight_ui::audit::NativeUiAudit>().text_inputs.iter().find_map(|(id,v)|(id.contains("settings")&&id.ends_with("search")).then(||v.upgrade()).flatten()).ok_or_else(||anyhow::anyhow!("search editor"))?;
                editor.update(c,|e,c|{let n=e.text_length_utf16(w,c).unwrap();e.focus_native_range(0..n,w,c);});
                Ok::<_,anyhow::Error>(())
            })??;
            frame(h,c).await?;shot(h,&out,"input-selection",c)?;
            anyhow::ensure!(pixels(&out,"input-selection",[45,106,79])?>80,"selection author background absent");
            // Reopen the saved project. The Workshop tab transfers the current
            // appearance into a new project, rather than selecting the installed one.
            h.update(c,|a,_,c|a.set_active_tool(Some(TitleBarTool::Appearance),c))?;
            action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::SelectSource(format!("workshop:{typography_project_id}"))),c).await?;
            let mut project=h.update(c,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
            anyhow::ensure!(project.id==typography_project_id && project.base.css.contains("tabular-nums"),"saved typography project was not reopened");
            project.base.css=project.base.css.replace("tabular-nums","proportional-nums");
            action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopReplaceProject(Box::new(project))),c).await?;
            apply_workshop(h,c).await?;
            h.update(c,|a,_,c|a.set_active_tool(Some(TitleBarTool::Settings),c))?;frame(h,c).await?;
            shot(h,&out,"input-proportional",c)?;
            let typography=input_typography(c)?;
            anyhow::ensure!(typography["features"].as_array().unwrap().contains(&json!(["pnum",1])),"proportional feature did not reach shaping: {typography}");
            anyhow::ensure!(typography["features"].as_array().unwrap().contains(&json!(["ss01",1])),"explicit feature lost when changing numeric variant: {typography}");
            anyhow::ensure!(typography["ones"].as_f64().unwrap()<typography["eights"].as_f64().unwrap(),"proportional advances unchanged: {typography}");
            fs::write(out.join("typography-proportional.json"),serde_json::to_vec_pretty(&typography)?)?;
            action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopUninstall),c).await?;
            for _ in 0..80 {frame(h,c).await?;if !h.update(c,|a,_,_|a.workshop_package_pending())?{break;}}
            frame(h,c).await?;shot(h,&out,"input-uninstalled",c)?;
            anyhow::ensure!(pixels(&out,"input-uninstalled",[45,106,79])?==0,"selection color survived uninstall");
            anyhow::ensure!(pixels(&out,"input-uninstalled",[194,79,19])?==0,"caret color survived uninstall");
            anyhow::ensure!(!input_typography(c)?["features"].as_array().unwrap().contains(&json!(["pnum",1])),"font variant survived uninstall");
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"offlineCancel":true,"offlineCompleted":true,"pendingCleared":true,"placeholder":true,"focusPlaceholder":true,"selection":true,"caret":true,"fontVariants":true,"uninstall":true}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=shot(h,&out,"failure",c);}
        let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|c|c.quit());
    }).detach();
}
