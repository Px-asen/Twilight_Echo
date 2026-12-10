//! Original saved SongList projects through the shared native preview and live library.
use super::*;
use appearance_controller::Event;
use twilight_theme::{ThemeTone, WorkshopProject, WorkshopSurface};
use twilight_ui::workspaces::{appearance_workspace::{AppearancePartId,WorkshopPreviewState},settings_workspace::AppearanceSettingsCommand};
type F<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + 'a>>;
pub(super) fn event(h:H,event:Event,cx:&mut AsyncApp)->F<'_>{Box::pin(action(h,AppEvent::AppearanceDomainEvent(event),cx))}
pub(super) fn frames(h:H,cx:&mut AsyncApp)->F<'_>{Box::pin(async move{for _ in 0..4{Box::pin(super::frame(h,cx)).await?;}Ok(())})}
fn stable(h:H,width:u16,cx:&mut AsyncApp)->F<'_>{Box::pin(async move{
    for _ in 0..100 {
        Box::pin(super::frame(h,cx)).await?;
        let ready=h.update(cx,|_,_,cx|{
            let marks=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
            marks.get("appearance-native-viewport").and_then(|r|r.first()).is_some_and(|r|r[0]==width as f32&&r[1]==760.)
                && marks.iter().any(|(k,r)|k.starts_with("appearance-workshop-captured-local.library-")&&r.first().is_some_and(|r|r[2]==r[3]))
        })?;
        if ready {return frames(h,cx).await;}
    }
    anyhow::bail!("library preview {width} did not settle")
})}
pub(super) fn mouse(h:H,index:Option<usize>,click:bool,control:bool,cx:&mut AsyncApp)->anyhow::Result<()>{
    cx.update_window(h.into(),|_,w,cx|{
        hidden(w)?;
        let p=if let Some(index)=index {
            let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(&format!("library-row-{index}")).and_then(|r|r.first()).ok_or_else(||anyhow::anyhow!("row {index} absent"))?;
            gpui::point(px(b[0]+8.),px(b[1]+b[3]/2.))
        }else{gpui::point(px(630.),px(15.))};
        w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position:p,..Default::default()}),cx);
        if click {
            let modifiers=gpui::Modifiers{control,..Default::default()};
            w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent{position:p,button:gpui::MouseButton::Left,click_count:1,modifiers,..Default::default()}),cx);
            w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent{position:p,button:gpui::MouseButton::Left,click_count:1,modifiers,..Default::default()}),cx);
        }
        Ok::<_,anyhow::Error>(())
    })?
}
pub(super) fn safe(rt:&TwilightRuntime)->anyhow::Result<()> {
    let native=rt.app().playback().native().ok_or_else(||anyhow::anyhow!("native bridge missing"))?;
    anyhow::ensure!(native.router.committed_config().output.as_str()=="bridge-pcm"&&native.engine.playback_info()?.output_info.actual_backend=="bridge-pcm","library probe output left bridge PCM");
    Ok(())
}
fn snapshot(h:H,out:&Path,name:&str,preview:bool,source:&serde_json::Value,cx:&mut AsyncApp)->anyhow::Result<serde_json::Value>{
    shot(h,out,name,cx)?;
    let native=h.update(cx,|app,w,cx|{
        let page=app.local_pages.read(cx);
        let audit=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let prefix=format!("window:{:?}:",w.window_handle().window_id());
        let styles=audit.iter().filter_map(|(key,value)|{
            let k=if preview {if key.starts_with("window:"){return None;}key.as_str()}else{key.strip_prefix(&prefix)?};
            if !["song-list","table-view","track-","col-","duration-","selection-","empty-"].iter().any(|p|k.starts_with(p)){return None;}
            Some((k.to_owned(),json!({"properties":value.properties,"contentSize":value.content_size.map(|s|[s.width,s.height]),"fontPx":value.font_px})))
        }).collect::<std::collections::BTreeMap<_,_>>();
        let ui_audit=cx.global::<twilight_ui::audit::NativeUiAudit>();let marks=&ui_audit.elements;
        let rows=page.library_rows.as_ref().map(|s|(s.read)(0..s.total)).transpose().map_err(|e|anyhow::anyhow!("{e:?}"))?.unwrap_or_default();
        Ok::<_,anyhow::Error>(json!({"styles":styles,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"scroll":-page.table_scroll.0.borrow().base_handle.offset().y.as_f32(),"limit":page.table_scroll.0.borrow().base_handle.max_offset().y.as_f32(),"selected":page.selection.selected_ranges,"ids":rows.iter().map(|(_,r)|&r.id).collect::<Vec<_>>(),"menuOpen":app.shell.read(cx).model.menu_open,"metrics":ui_audit.values.iter().filter(|(k,_)|k.starts_with("library-scroll:")).collect::<std::collections::BTreeMap<_,_>>(),"marks":marks.iter().filter(|(k,_)|k.starts_with("sl-")||k.starts_with("library-")||k.starts_with("catalog-")).collect::<std::collections::BTreeMap<_,_>>()}))
    })??;
    let value=json!({"name":name,"preview":preview,"source":source,"native":native});
    if name=="preview-height-scroll" {
        anyhow::ensure!(native["metrics"].as_object().is_some_and(|values|values.values().any(|value|value.as_str().and_then(|v|serde_json::from_str::<serde_json::Value>(v).ok()).is_some_and(|v|v["count"]==48&&v["offset"].as_f64().is_some_and(|n|(n-1000.).abs()<1.)))),"preview programmatic scroll was not captured");
    }
    fs::write(out.join(format!("{name}-receipt.json")),serde_json::to_vec_pretty(&value)?)?;
    Ok(value)
}
fn apply(h:H,project:WorkshopProject,cx:&mut AsyncApp)->F<'_>{Box::pin(async move{
    h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
    frames(h,cx).await?;
    event(h,Event::WorkshopImported(Ok(project.clone())),cx).await?;
    event(h,Event::WorkshopApply,cx).await?;
    h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::SelectPage("allSongs".into()))))?;
    frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|app,_,cx|app.shell.read(cx).model.active_tool.is_none())?,"applied library did not navigate");
    Ok(())
})}
pub(super) fn resize(h:H,hwnd:usize,width:i32,cx:&mut AsyncApp)->F<'_>{Box::pin(async move{
    cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(hwnd,width,727)}).await?;
    frames(h,cx).await
})}
pub(super) fn start(h:H,rt:Arc<TwilightRuntime>,out:PathBuf,done:Arc<Mutex<Option<anyhow::Result<()>>>>,cx:&mut App){
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move|cx|{
        let result=async{
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_LIBRARY_CSS_CASES")?);
            let fixture:serde_json::Value=serde_json::from_slice(&fs::read(&input)?)?;
            let cases=fixture["records"].as_array().ok_or_else(||anyhow::anyhow!("library source cases absent"))?;
            let project=|key:&str|serde_json::from_value::<WorkshopProject>(fixture["projects"][key].clone());
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            resize(h,hwnd,1264,cx).await?;safe(&rt)?;
            rt.app().update_settings(|s|s.track_activation_mode=twilight_core::TrackActivationMode::DoubleClick)?;
            let mut records=Vec::new();
            h.update(cx,|app,_,cx|{app.shared.lock().unwrap().draft_bar.update(cx,|b,_|b.reload());app.set_active_tool(Some(TitleBarTool::Appearance),cx)})?;
            Box::pin(action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx)).await?;
            let mut loaded=String::new();
            let control_refresh=std::env::var_os("TWILIGHT_GPUI_LIBRARY_CONTROL_REFRESH").is_some();
            for case in cases.iter().filter(|c|c["preview"]==true && std::env::var_os("TWILIGHT_GPUI_LIBRARY_PRODUCTION_ONLY").is_none()&&(!control_refresh||matches!(c["name"].as_str(),Some("preview-authored"|"preview-container-640"|"preview-height-scroll")))) {
                let name=case["name"].as_str().unwrap();let key=case["projectKey"].as_str().unwrap();
                let width=case["computed"]["viewport"][0].as_u64().unwrap() as u16;
                let scroll=case["computed"]["scrollTop"].as_f64().unwrap_or(0.);
                unsafe{std::env::set_var("TWILIGHT_GPUI_LIBRARY_PREVIEW_SCROLL",scroll.to_string());}
                if loaded!=key {
                    event(h,Event::WorkshopImported(Ok(project(key)?)),cx).await?;
                    Box::pin(action(h,AppEvent::AppearanceTone(ThemeTone::PureWhite),cx)).await?;
                    event(h,Event::WorkshopSelectSurface(WorkshopSurface::LocalLibrary),cx).await?;
                    event(h,Event::WorkshopTool(None),cx).await?;
                    event(h,Event::WorkshopCanvasEditing(true),cx).await?;
                    Box::pin(action(h,AppEvent::AppearancePart(AppearancePartId::Overview),cx)).await?;
                    loaded=key.into();
                }
                event(h,Event::WorkshopPreviewState(if name=="preview-empty"{WorkshopPreviewState::Empty}else{WorkshopPreviewState::Normal}),cx).await?;
                // Force a fresh shared-component capture when only the fixture's
                // programmatic scroll changed; the shipping preview stays inert.
                event(h,Event::WorkshopWidth(if width==1180{760}else{1180}),cx).await?;
                event(h,Event::WorkshopWidth(width),cx).await?;stable(h,width,cx).await?;
                let generation=h.update(cx,|app,_,_|app.appearance_domain.workshop_save_generation)?;
                event(h,Event::WorkshopSaveDraft(generation),cx).await?;
                let adopted=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
                let stored:WorkshopProject=serde_json::from_slice(&fs::read(rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{}.json",adopted.id)))?)?;
                anyhow::ensure!(stored.css==project(key)?.css,"{name}: saved CSS changed");
                records.push(snapshot(h,&out,name,true,&case["computed"],cx)?);
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"completed":false}))?)?;
            }
            unsafe{std::env::remove_var("TWILIGHT_GPUI_LIBRARY_PREVIEW_SCROLL");}
            let mut applied=String::new();
            let mut activation=serde_json::Value::Null;
            for case in cases.iter().filter(|c|c["preview"]==false&&(!control_refresh||matches!(c["name"].as_str(),Some("production-authored"|"production-dark")))) {
                let name=case["name"].as_str().unwrap();let key=case["projectKey"].as_str().unwrap();
                if applied!=key {apply(h,project(key)?,cx).await?;applied=key.into();}
                let width=case["computed"]["viewport"][0].as_i64().unwrap() as i32;
                resize(h,hwnd,width,cx).await?;
                let open=name=="production-sidebar";
                if h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)?!=open {
                    h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu)))?;frames(h,cx).await?;
                }
                if name=="production-dark" || name=="production-hover" {
                    h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::AppearanceDomainEvent(Event::SettingsCommand(AppearanceSettingsCommand::SetThemeMode(if name=="production-dark"{"dark"}else{"pureWhite"}.into())))))?;
                    frames(h,cx).await?;
                }
                match name {
                    "production-hover"|"production-selected-hover"=>{mouse(h,Some(1),false,false,cx)?;},
                    "production-selected"=>{mouse(h,Some(1),true,true,cx)?;mouse(h,None,false,false,cx)?;},
                    "production-selected-playing"=>{
                        safe(&rt)?;super::super::lyrics_settings_probe::key(h,"enter",cx)?;
                        for _ in 0..40{frames(h,cx).await?;if rt.app().playback().snapshot().window.is_some_and(|w|w.current.is_some_and(|r|r.track_id=="a2")){break;}}
                        safe(&rt)?;rt.app().playback().pause()?;mouse(h,None,false,false,cx)?;
                    },
                    "production-playing"=>{click(h,"sl-bulk-clear",cx)?;mouse(h,None,false,false,cx)?;},
                    "production-key-selected"=>{mouse(h,Some(0),true,false,cx)?;super::super::lyrics_settings_probe::key(h,"space",cx)?;mouse(h,None,false,false,cx)?;},
                    "production-container-760"=>{
                        // Apply returns through real navigation, which may already clear
                        // selection. Only click the visible control when it is present.
                        if h.update(cx,|app,_,cx|app.local_pages.read(cx).selection.selected_count()>0)? {
                            click(h,"sl-bulk-clear",cx)?;
                        }
                        mouse(h,None,false,false,cx)?;
                    },
                    "production-height-scroll"=>{h.update(cx,|app,w,cx|{app.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(gpui::point(px(0.),px(-1000.)));w.refresh();})?;},
                    "production-height-activation"=>{
                        let index=h.update(cx,|_,w,cx|{
                            cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter().filter_map(|(id,boxes)|{
                                let index=id.strip_prefix("library-row-")?.parse::<usize>().ok()?;let b=boxes.first()?;
                                (b[1]>=50.&&b[1]+b[3]<w.viewport_size().height.as_f32()-110.).then_some(index)
                            }).min().ok_or_else(||anyhow::anyhow!("no fully visible row after scrolling"))
                        })??;
                        mouse(h,Some(index),true,false,cx)?;super::super::lyrics_settings_probe::key(h,"enter",cx)?;
                        frames(h,cx).await?;safe(&rt)?;rt.app().playback().pause()?;
                        let queue=rt.app().playback().snapshot().window.ok_or_else(||anyhow::anyhow!("queue absent after activation"))?;
                        anyhow::ensure!(queue.current.as_ref().is_some_and(|r|r.track_id==format!("a{}",index+1)),"scrolled Enter targeted wrong track");
                        activation=json!({"nativeVisibleIndex":index,"nativeTrack":queue.current.map(|r|r.track_id),"sourceVisibleTrack":case["activatedId"],"queueIndex":queue.queue.index,"queueTotal":queue.queue.total});
                    },
                    "production-restored"=>{h.update(cx,|app,w,cx|{app.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(gpui::point(px(0.),px(0.)));w.refresh();})?;mouse(h,None,false,false,cx)?;},
                    _=>{mouse(h,None,false,false,cx)?;}
                }
                frames(h,cx).await?;
                records.push(snapshot(h,&out,name,false,&case["computed"],cx)?);
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"completed":false,"activation":activation}))?)?;
            }
            if control_refresh {
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"originalCases":input,"records":records,"completed":true,"controlRefresh":true,"savedReadback":true}))?)?;
                h.update(cx,|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
                return Ok::<_,anyhow::Error>(());
            }
            // The original fixed 68px spacer loses its final row when author CSS
            // sets height:84px!important. Exercise the corrected 88px stride.
            apply(h,project("height")?,cx).await?;
            h.update(cx,|app,w,cx|{app.local_pages.read(cx).table_scroll.scroll_to_item_strict(11,gpui::ScrollStrategy::Bottom);w.refresh();})?;
            frames(h,cx).await?;mouse(h,Some(11),true,false,cx)?;super::super::lyrics_settings_probe::key(h,"enter",cx)?;
            for _ in 0..40{frames(h,cx).await?;if rt.app().playback().snapshot().window.is_some_and(|w|w.current.is_some_and(|r|r.track_id=="a12")){break;}}
            safe(&rt)?;rt.app().playback().pause()?;
            let queue=rt.app().playback().snapshot().window.ok_or_else(||anyhow::anyhow!("last-row queue absent"))?;
            anyhow::ensure!(queue.current.as_ref().is_some_and(|r|r.track_id=="a12")&&queue.queue.index==11&&queue.queue.total==12,"last row Enter did not preserve complete query");
            let ids=twilight_core::twilight_db::queue::read_queue_page(rt.app().db(),&queue.queue.id,0,12)?.items.into_iter().map(|r|r.track_id).collect::<Vec<_>>();
            anyhow::ensure!(ids==(1..=12).map(|i|format!("a{i}")).collect::<Vec<_>>(),"queue IDs reordered");
            records.push(snapshot(h,&out,"production-height-last-row",false,&serde_json::Value::Null,cx)?);
            // Float controls remain above the player now that the page itself
            // scrolls. Exercise their public pointer path without changing queue.
            click(h,"catalog-top",cx)?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).table_scroll.0.borrow().base_handle.offset().y.as_f32().abs()<1.)?,"back-to-top did not reset the whole page");
            records.push(snapshot(h,&out,"production-height-top",false,&serde_json::Value::Null,cx)?);
            click(h,"catalog-locate",cx)?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx,|_,w,cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("library-row-11").and_then(|rows|rows.first()).is_some_and(|b|b[1]>=40.&&b[1]+b[3]<=w.viewport_size().height.as_f32()-110.))?,"locate did not reveal the last row above the player");
            anyhow::ensure!(rt.app().playback().snapshot().window.is_some_and(|q|q.queue.index==11&&q.queue.total==12&&q.current.is_some_and(|r|r.track_id=="a12")),"locator changed playback queue");
            records.push(snapshot(h,&out,"production-height-locate",false,&serde_json::Value::Null,cx)?);
            let applied_css=project("height")?.css;
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
            let reopened=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.css.clone())?;
            anyhow::ensure!(reopened==applied_css,"reopening Workshop lost applied CSS");
            event(h,Event::WorkshopUninstall,cx).await?;
            h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::SelectPage("allSongs".into()))))?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx,|_,w,cx|ActiveThemeState::for_window(w,cx).is_some_and(|t|t.workshop_runtime.is_none()))?,"uninstall left native CSS active");
            h.update(cx,|app,w,cx|{app.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(gpui::point(px(0.),px(0.)));w.refresh();})?;frames(h,cx).await?;
            records.push(snapshot(h,&out,"production-uninstalled",false,&serde_json::Value::Null,cx)?);
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"originalCases":input,"records":records,"completed":true,"savedReadback":true,"applyReopen":true,"uninstalled":true,"topAndLocate":true,"activation":activation,"lastRow":{"id":"a12","index":11,"ids":ids,"backend":"bridge-pcm"}}))?)?;
            h.update(cx,|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=shot(h,&out,"failure-library",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
