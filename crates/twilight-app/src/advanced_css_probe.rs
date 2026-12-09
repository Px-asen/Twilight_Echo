//! Authored hit-testing and display on the real Settings input, in an isolated window.
use super::*;
use gpui::*;
use serde_json::{Value,json};
use super::lyrics_settings_probe::{click,frame};
type H=WindowHandle<TwilightDesktopApp>;

async fn event(h:H,event:appearance_controller::Event,c:&mut AsyncApp)->anyhow::Result<()> {
    h.update(c,|a,_,_|push_event(&a.event_queue,AppEvent::AppearanceDomainEvent(event)))?;
    frame(h,c).await
}
async fn apply(h:H,c:&mut AsyncApp)->anyhow::Result<()> {
    event(h,appearance_controller::Event::WorkshopApply,c).await?;
    for _ in 0..80 {
        frame(h,c).await?;
        if !h.update(c,|a,_,_|a.workshop_package_pending())? {
            let error=h.update(c,|a,_,_|a.shared.lock().unwrap().appearance_workspace.source_error.clone())?;
            anyhow::ensure!(error.is_empty(),"install: {error}");
            return Ok(());
        }
    }
    anyhow::bail!("workshop install timed out")
}
fn editor(c:&App)->anyhow::Result<Entity<twilight_ui::settings_text_input::SettingsTextInput>> {
    c.global::<twilight_ui::audit::NativeUiAudit>().text_inputs.iter()
        .find_map(|(id,e)|(id.contains("settings")&&id.ends_with("search")).then(||e.upgrade()).flatten())
        .ok_or_else(||anyhow::anyhow!("settings input"))
}
fn focused(h:H,c:&mut AsyncApp)->anyhow::Result<bool> {
    c.update_window(h.into(),|_,w,c|Ok::<_,anyhow::Error>(editor(c)?.read(c).focus_handle().is_focused(w)))?
}
fn typography(c:&mut AsyncApp)->anyhow::Result<Value> {
    let raw=c.update(|c|c.global::<twilight_ui::audit::NativeUiAudit>().values.iter().find(|(id,_)|id.contains("settings")&&id.ends_with("search-typography")).map(|(_,v)|v.clone())).ok_or_else(||anyhow::anyhow!("font audit"))?;
    Ok(serde_json::from_str(&raw)?)
}
fn shot(h:H,out:&std::path::Path,name:&str,c:&mut AsyncApp)->anyhow::Result<Value> {
    c.update_window(h.into(),|_,w,c| {
        w.draw(c).clear(c);
        let value=json!({"focused":editor(c)?.read(c).focus_handle().is_focused(w),"rect":c.global::<twilight_ui::audit::NativeUiAudit>().elements.get("settings-search-input")});
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&value)?)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_,anyhow::Error>(value)
    })?
}
fn text_layout(c:&mut AsyncApp)->anyhow::Result<Value> {
    let raw=c.update(|c|c.global::<twilight_ui::audit::NativeUiAudit>().values.iter().find(|(id,_)|id.contains("settings")&&id.ends_with("search-text-layout")).map(|(_,v)|v.clone())).ok_or_else(||anyhow::anyhow!("text layout audit"))?;
    Ok(serde_json::from_str(&raw)?)
}
fn click_point(h:H,x:f32,y:f32,c:&mut AsyncApp)->anyhow::Result<()> {
    c.update_window(h.into(),|_,w,c|{
        let position=point(px(x),px(y));
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position,..Default::default()}),c);
        w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position,button:MouseButton::Left,click_count:1,..Default::default()}),c);
        w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position,button:MouseButton::Left,click_count:1,..Default::default()}),c);
    })?;Ok(())
}
async fn settings(h:H,c:&mut AsyncApp)->anyhow::Result<()> {
    h.update(c,|a,w,c| {a.set_active_tool(Some(TitleBarTool::Settings),c);a.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::General;w.blur(c);})?;
    frame(h,c).await
}
pub(super) fn start(h:H,rt:Arc<TwilightRuntime>,out:PathBuf,done:Arc<Mutex<Option<anyhow::Result<()>>>>,cx:&mut App) {
    cx.spawn(async move|c| {
        let result=async {
            super::navigation_motion_probe::resize(h,1480.,850.,c).await?;
            settings(h,c).await?;
            if std::env::var_os("TWILIGHT_GPUI_CSS_FONT_STACK").is_some() || std::env::var_os("TWILIGHT_GPUI_CSS_TEXT_FLOW").is_some() {
                c.update_window(h.into(),|_,w,c|{editor(c)?.update(c,|e,c|e.replace_text_in_range(Some(0..0),"MiWi 120",w,c));w.blur(c);Ok::<_,anyhow::Error>(())})??;
                frame(h,c).await?;
            }
            let baseline=shot(h,&out,"baseline",c)?;
            let baseline_typography=typography(c)?;
            h.update(c,|a,_,c|a.set_active_tool(Some(TitleBarTool::Appearance),c))?;
            h.update(c,|a,_,_|push_event(&a.event_queue,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop)))?;
            frame(h,c).await?;
            let mut project=h.update(c,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
            let id=project.id.clone();
            project.base.structured=None;project.base.editor=None;project.base.variables.clear();project.layers=None;project.css.clear();
            let visibility=std::env::var_os("TWILIGHT_GPUI_CSS_VISIBILITY").is_some();
            let fonts=std::env::var_os("TWILIGHT_GPUI_CSS_FONT_STACK").is_some();
            let text_flow=std::env::var_os("TWILIGHT_GPUI_CSS_TEXT_FLOW").is_some();
            let cases:&[(&str,&str,bool)]=if text_flow { &[
                ("text-center","#settings-search-input{text-align:center}.settings-page-header{text-align:center}",true),
                ("text-right","#settings-search-input{text-align:right}.settings-page-header{text-align:right}",true),
                ("text-left","#settings-search-input{text-align:left}.settings-page-header{text-align:left}",true),
                ("text-ellipsis",".settings-page-description{width:120px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;color:#ae1267}",true),
                ("text-clip",".settings-page-description{width:120px;overflow:hidden;white-space:nowrap;text-overflow:clip;color:#ae1267}",true),
                ("text-restored","#settings-search-input{text-align:initial}.settings-page-header{text-align:initial}",true),
            ] } else if fonts { &[
                ("font-italic","#settings-search-input{font-family:'Courier New';font-style:italic;font-weight:400}",true),
                ("font-fallback","#settings-search-input{font-family:'Twilight Missing Acceptance Font','Courier New';font-style:normal;font-weight:400}",true),
                ("font-kerning-none","#settings-search-input{font-family:'Inter';font-kerning:none}",true),
                ("font-feature-override","#settings-search-input{font-family:'Inter';font-kerning:none;font-feature-settings:'kern' 1}",true),
                ("font-restored","#settings-search-input{font-family:'Inter';font-style:normal}",true),
            ] } else if visibility { &[
                ("visibility-hidden",".settings-search-box{visibility:hidden;background:#dce9f6}#settings-search-input::placeholder{color:#ae1267}",false),
                ("visible-child",".settings-search-box{visibility:hidden;background:#dce9f6}#settings-search-input{visibility:visible}#settings-search-input::placeholder{color:#ae1267}",true),
                ("invisible-input",".settings-search-box{background:#dce9f6}#settings-search-input{visibility:hidden}#settings-search-input::placeholder{color:#ae1267}",false),
                ("visibility-restored",".settings-search-box{visibility:visible;background:#dce9f6}#settings-search-input{visibility:visible}#settings-search-input::placeholder{color:#ae1267}",true),
            ] } else { &[
                ("pointer-none",".settings-preview-page{pointer-events:none}.settings-search-box{background:#dce9f6}",false),
                ("child-auto",".settings-preview-page{pointer-events:none}.settings-search-box{pointer-events:auto;background:#dce9f6}",true),
                ("input-none",".settings-search-box{pointer-events:auto}#settings-search-input{pointer-events:none}",false),
                ("input-auto",".settings-search-box{pointer-events:none}#settings-search-input{pointer-events:auto}",true),
                ("input-hidden","#settings-search-input{display:none}",false),
                ("display-none",".settings-search-box{display:none;background:#dce9f6}",false),
                ("display-restored",".settings-search-box{display:flex;pointer-events:auto;background:#dce9f6}",true),
                ("border-box",".settings-search-box.settings-nav-search{box-sizing:border-box;width:160px;height:40px;padding:6px 12px;border:2px solid #c24f13}",true),
                ("content-box",".settings-search-box.settings-nav-search{box-sizing:content-box;width:160px;height:40px;padding:6px 12px;border:2px solid #c24f13}",true),
            ] };
            for (index,(name,css,can_focus)) in cases.iter().enumerate() {
                if index>0 {
                    h.update(c,|a,_,c|a.set_active_tool(Some(TitleBarTool::Appearance),c))?;
                    event(h,appearance_controller::Event::SelectSource(format!("workshop:{id}")),c).await?;
                    project=h.update(c,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
                    anyhow::ensure!(project.id==id,"wrong project");
                }
                project.base.css=css.to_string();
                event(h,appearance_controller::Event::WorkshopReplaceProject(Box::new(project.clone())),c).await?;
                apply(h,c).await?;
                settings(h,c).await?;
                if *name!="display-none" {click(h,"settings-search-input",c)?;frame(h,c).await?;}
                anyhow::ensure!(focused(h,c)?==*can_focus,"{name}: wrong pointer focus");
                let state=shot(h,&out,name,c)?;
                if text_flow {
                    let layout=text_layout(c)?;
                    let factor=match *name {"text-center"=>0.5,"text-right"=>1.,_=>0.};
                    let x=layout["bounds"][0].as_f64().unwrap();let width=layout["bounds"][2].as_f64().unwrap();
                    let shaped=layout["width"].as_f64().unwrap();let origin=layout["origin"][0].as_f64().unwrap();
                    anyhow::ensure!((origin-x-(width-shaped)*factor).abs()<0.1,"{name}: alignment {layout}");
                    let y=(layout["bounds"][1].as_f64().unwrap()+10.) as f32;
                    click_point(h,(origin+1.) as f32,y,c)?;frame(h,c).await?;
                    anyhow::ensure!(text_layout(c)?["selection"]==json!([0,0]),"{name}: start click does not match painted text: {}",text_layout(c)?);
                    click_point(h,(origin+shaped-1.) as f32,y,c)?;frame(h,c).await?;
                    anyhow::ensure!(text_layout(c)?["selection"]==json!([8,8]),"{name}: end click does not match painted text: {}",text_layout(c)?);
                    fs::write(out.join(format!("{name}-text-layout.json")),serde_json::to_vec_pretty(&text_layout(c)?)?)?;
                    let bounds=c.update(|c|c.global::<twilight_ui::audit::NativeUiAudit>().elements.get("settings-page-description").cloned());
                    fs::write(out.join(format!("{name}-description.json")),serde_json::to_vec_pretty(&bounds)?)?;
                }
                if fonts {
                    let typography=typography(c)?;
                    let family=if matches!(*name,"font-italic"|"font-fallback"){"Courier New"}else{"Inter"};
                    let style=if *name=="font-italic"{"Italic"}else{"Normal"};
                    anyhow::ensure!(typography["resolvedFamily"]==family && typography["fontStyle"]==style,"{name}: shaping font {typography}");
                    if family=="Courier New" {anyhow::ensure!((typography["narrow"].as_f64().unwrap()-typography["wide"].as_f64().unwrap()).abs()<0.01,"fallback did not produce monospace advances");}
                    if family=="Inter" {
                        let expected=if *name=="font-kerning-none"{84.25}else{85.89583587646484};
                        anyhow::ensure!((typography["wide"].as_f64().unwrap()-expected).abs()<0.01,"{name}: Inter kerning differs from original: {typography}");
                    }
                    fs::write(out.join(format!("{name}-typography.json")),serde_json::to_vec_pretty(&typography)?)?;
                }
                if visibility {
                    let pixels=image::open(out.join(format!("{name}.png")))?.to_rgba8();
                    let count=|color:[u8;3]|pixels.pixels().filter(|p|p.0[..3]==color).count();
                    let text_visible=matches!(*name,"visible-child"|"visibility-restored");
                    let box_visible=matches!(*name,"invisible-input"|"visibility-restored");
                    anyhow::ensure!((count([174,18,103])>5)==text_visible,"{name}: text paint differs from visibility");
                    anyhow::ensure!((count([220,233,246])>100)==box_visible,"{name}: box paint differs from visibility");
                }
                if *name=="display-none" {
                    anyhow::ensure!(state["rect"][0][3].as_f64().unwrap_or(-1.)<1.,"display:none kept its layout box: {state}");
                    let pixels=image::open(out.join(format!("{name}.png")))?.to_rgba8();
                    anyhow::ensure!(pixels.pixels().all(|p|p.0[..3]!=[220,233,246]),"hidden input background still painted");
                } else if matches!(*name,"border-box"|"content-box") {
                    let expected=if *name=="border-box" {[160.,40.]}else{[188.,56.]};
                    anyhow::ensure!(state["rect"][0][2]==json!(expected[0]) && state["rect"][0][3]==json!(expected[1]),"{name}: wrong border box: {state}");
                } else {
                    anyhow::ensure!(state["rect"]==baseline["rect"],"{name}: pointer policy changed geometry");
                }
            }
            event(h,appearance_controller::Event::WorkshopUninstall,c).await?;
            for _ in 0..80 {frame(h,c).await?;if !h.update(c,|a,_,_|a.workshop_package_pending())?{break;}}
            settings(h,c).await?;click(h,"settings-search-input",c)?;frame(h,c).await?;
            anyhow::ensure!(focused(h,c)?,"uninstall retained pointer policy");
            let restored=shot(h,&out,"uninstalled",c)?;
            anyhow::ensure!(restored["rect"]==baseline["rect"],"uninstall changed geometry");
            if fonts {anyhow::ensure!(typography(c)?==baseline_typography,"uninstall retained font styling");}
            if text_flow {
                anyhow::ensure!(text_layout(c)?["align"]=="Left","uninstall retained text alignment");
                fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"textAlignment":true,"clickMapping":true,"overflow":true,"restore":true,"uninstall":true}))?)?;
                return Ok(());
            }
            let receipt=if fonts {json!({"passed":true,"fontFamily":true,"fontStyle":true,"fallback":true,"restore":true,"uninstall":true})}else if visibility {json!({"passed":true,"visibilityHidden":true,"visibleDescendant":true,"layoutPreserved":true,"uninstall":true})}else{json!({"passed":true,"pointerNone":true,"descendantAuto":true,"displayNone":true,"boxSizing":true,"restore":true,"uninstall":true})};
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&receipt)?)?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result {let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=shot(h,&out,"failure",c);}
        let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|c|c.quit());
    }).detach();
}
