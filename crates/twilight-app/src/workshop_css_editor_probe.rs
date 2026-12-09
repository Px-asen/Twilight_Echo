//! Real private-window text services, diagnostic actions and saved workshop project.
use super::*;
use gpui::{prelude::*,*};
use serde_json::{json,Value};
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow,IsIconic,IsWindowVisible};
async fn draw(h:H,c:&mut AsyncApp)->anyhow::Result<()>{
    for _ in 0..2{c.update_window(h.into(),|_,w,c|{
        let hwnd=crate::capture::extract_window_hwnd(w).ok_or_else(||anyhow::anyhow!("missing HWND"))?;
        anyhow::ensure!(w.is_visible()&&unsafe{IsWindowVisible(hwnd).as_bool()&&!IsIconic(hwnd).as_bool()&&GetForegroundWindow()!=hwnd});
        c.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.clear();w.refresh();w.draw(c).clear(c);Ok::<_,anyhow::Error>(())
    })??;c.background_executor().timer(std::time::Duration::from_millis(45)).await;}Ok(())
}
async fn dispatch(h:H,e:AppEvent,c:&mut AsyncApp)->anyhow::Result<()>{h.update(c,|a,_,_|push_event(&a.event_queue,e))?;draw(h,c).await}
async fn app(h:H,e:Event,c:&mut AsyncApp)->anyhow::Result<()>{dispatch(h,AppEvent::AppearanceDomainEvent(e),c).await}
fn rec(h:H,c:&mut AsyncApp)->anyhow::Result<Value>{Ok(h.update(c,|a,w,c|{let g=a.shared.lock().unwrap();let m=&g.appearance_workspace;
    let markers=c.global::<twilight_ui::audit::NativeUiAudit>().elements.keys().filter(|k|k.contains("ws-locate")||k.contains("ws-diag")||k.contains("ws-base-css")||k.contains("ws-raw-css")).cloned().collect::<Vec<_>>();
    json!({"id":m.workshop.project.id,"css":m.workshop.project.css,"base":m.workshop.project.base.css,"tool":format!("{:?}",m.workshop_tool),"errors":m.workshop.diagnostics.errors,
        "diagnostics":m.workshop.diagnostics.diagnostics,"trial":m.workshop_live_preview,"preview":m.workshop.preview_runtime.as_ref().map(|r|&r.compiled.css),
        "runtimeCss":twilight_ui::ActiveThemeState::for_window(w,c).and_then(|t|t.workshop_runtime.as_ref()).map(|r|&r.compiled.css),"error":m.source_error,"markers":markers})
})?)}
async fn wait(h:H,c:&mut AsyncApp,what:&str,test:impl Fn(&Value)->bool)->anyhow::Result<Value>{for _ in 0..50{draw(h,c).await?;let v=rec(h,c)?;if test(&v){return Ok(v)}}let v=rec(h,c)?;anyhow::bail!("{what}: {}",serde_json::to_string(&v)?.chars().take(3500).collect::<String>())}
fn editor(h:H,suffix:&str,c:&mut AsyncApp)->anyhow::Result<Entity<twilight_ui::settings_text_input::SettingsTextInput>>{
    c.update_window(h.into(),|_,_,c|c.global::<twilight_ui::audit::NativeUiAudit>().text_inputs.iter().find_map(|(k,v)|k.ends_with(suffix).then(||v.upgrade()).flatten()).ok_or_else(||anyhow::anyhow!("missing editor {suffix}")))?
}
fn field(h:H,suffix:&str,c:&mut AsyncApp)->anyhow::Result<Value>{let e=editor(h,suffix,c)?;c.update_window(h.into(),|_,w,c|{
    let viewport=c.global::<twilight_ui::audit::NativeUiAudit>().elements.iter().find(|(k,_)|k.ends_with(suffix)).and_then(|(_,bs)|bs.last()).copied().ok_or_else(||anyhow::anyhow!("missing editor viewport {suffix}"))?;
    e.update(c,|e,c|{let range=e.selected_text_range(false,w,c).unwrap().range;let len=e.text_length_utf16(w,c).unwrap();let mut actual=None;
    let text=e.text_for_range(0..len,&mut actual,w,c).unwrap_or_default();let selected=e.text_for_range(range.clone(),&mut actual,w,c).unwrap_or_default();
    let bounds=e.bounds_for_range(range.clone(),Bounds::default(),w,c).ok_or_else(||anyhow::anyhow!("missing selection geometry"))?;
    let visible=bounds.top().as_f32()>=viewport[1]&&bounds.bottom().as_f32()<=viewport[1]+viewport[3];
    Ok(json!({"range":[range.start,range.end],"selected":selected,"focused":e.focus_handle().is_focused(w),"text":text,"selectionVisible":visible,"selectionBounds":[bounds.left().as_f32(),bounds.top().as_f32(),bounds.size.width.as_f32(),bounds.size.height.as_f32()],"viewport":viewport}))})
})?}
fn enter(h:H,suffix:&str,text:&str,all:bool,c:&mut AsyncApp)->anyhow::Result<()>{
    let e=editor(h,suffix,c)?;c.update_window(h.into(),|_,w,c|e.update(c,|e,c|{let r=all.then(||0..e.text_length_utf16(w,c).unwrap());e.replace_text_in_range(r,text,w,c)}))?;Ok(())
}
fn shot(h:H,out:&Path,name:&str,c:&mut AsyncApp)->anyhow::Result<()>{c.update_window(h.into(),|_,w,_|{w.render_to_image()?.save(out.join(format!("{name}.png")))?;Ok::<_,anyhow::Error>(())})??;fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&rec(h,c)?)?)?;Ok(())}
async fn click(h:H,suffix:&str,c:&mut AsyncApp)->anyhow::Result<()> {
    // The inspector's audit canvas is a child of its scroller: capture the
    // visible viewport before wheel events translate descendant coordinates.
    let viewport=c.update_window(h.into(),|_,_,c|c.global::<twilight_ui::audit::NativeUiAudit>().elements
        .get("appearance-workshop-inspector").and_then(|bs|bs.first()).copied())?.ok_or_else(||anyhow::anyhow!("missing inspector viewport"))?;
    for _ in 0..10{
        let clicked=c.update_window(h.into(),|_,w,c|{
            let audit=c.global::<twilight_ui::audit::NativeUiAudit>();
            let (_,bs)=audit.elements.iter().find(|(k,_)|k.ends_with(suffix)).ok_or_else(||anyhow::anyhow!("missing clickable {suffix}: {:?}",audit.elements.keys().filter(|k|k.contains("ws-")).take(24).collect::<Vec<_>>()))?;
            let b=bs.first().ok_or_else(||anyhow::anyhow!("empty bounds"))?;let p=point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.));
            let panel=&viewport;
            let top=px(panel[1].max(0.)+1.);let bottom=px(panel[1]+panel[3]).min(w.viewport_size().height)-px(1.);
            if p.y<top||p.y>bottom{
                w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position:point(px(panel[0]+panel[2]/2.),(top+bottom)/2.),delta:ScrollDelta::Pixels(point(px(0.),if p.y<top{px(480.)}else{px(-480.)})),..Default::default()}),c);return Ok(false)
            }
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:p,..Default::default()}),c);
            w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),c);
            w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),c);
            Ok::<_,anyhow::Error>(true)
        })??;draw(h,c).await?;if clicked{return Ok(())}
    }anyhow::bail!("could not reveal {suffix}")
}
pub(super) async fn run(h:H,out:&Path,rt:&TwilightRuntime,c:&mut AsyncApp)->anyhow::Result<()> {
    h.update(c,|_,w,_|crate::capture::present_motion_fixture(w,1264.,850.))??;
    super::super::super::navigation_motion_probe::resize(h,1264.,850.,c).await?;draw(h,c).await?;
    let result=flow(h,out,rt,c).await;
    if result.is_err(){let _=shot(h,out,"failed",c);}
    result
}
async fn flow(h:H,out:&Path,rt:&TwilightRuntime,c:&mut AsyncApp)->anyhow::Result<()>{
    let mut base=twilight_theme::create_workshop_template(format!("ws-{}",uuid::Uuid::new_v4()),"minimal")?;
    base.base.css="/* 来源行一 */\n.base-ok{}\n@import \"base-forbidden.css\";".into();
    dispatch(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),c).await?;
    app(h,Event::WorkshopImported(Ok(base)),c).await?;app(h,Event::WorkshopTool(Some(WorkshopTool::Diagnostics)),c).await?;
    let s=wait(h,c,"base diagnosis",|s|s["diagnostics"].as_array().is_some_and(|ds|ds.iter().any(|d|d["location"]["source"]=="base"))).await?;
    let idx=s["diagnostics"].as_array().unwrap().iter().position(|d|d["location"]["source"]=="base").unwrap();
    click(h,&format!("-ws-locate-{idx}"),c).await?;
    let ro=field(h,"-ws-base-css",c)?;anyhow::ensure!(ro["selected"]=="@"&&ro["focused"]==true&&ro["selectionVisible"]==true,"wrong base selection {ro}");
    enter(h,"-ws-base-css","DENIED",false,c)?;anyhow::ensure!(field(h,"-ws-base-css",c)?["text"]==ro["text"]);shot(h,out,"base-located",c)?;
    let mut valid=twilight_theme::create_workshop_template(format!("ws-{}",uuid::Uuid::new_v4()),"minimal")?;
    valid.css="/* 编辑 😀 */\n.control-btn.notification-btn {background-color:#21586b!important;}".into();
    app(h,Event::WorkshopImported(Ok(valid)),c).await?;app(h,Event::WorkshopTool(Some(WorkshopTool::Css)),c).await?;
    let baseline=wait(h,c,"valid editor",|s|s["errors"]==0&&s["css"].as_str().is_some_and(|s|s.contains("#21586b"))).await?;
    let id=baseline["id"].as_str().unwrap().to_owned();let raw=format!("/* 编辑 😀 */\n{}",(0..42).map(|i|format!("@import \"issue-{i}.css\";")).collect::<Vec<_>>().join("\n"));
    click(h,"-ws-raw-css",c).await?;enter(h,"-ws-raw-css",&raw,true,c)?;
    let invalid=wait(h,c,"all CSS diagnostics",|v|v["errors"].as_u64().unwrap_or(0)>=42).await?;
    anyhow::ensure!(invalid["preview"]==baseline["preview"],"invalid draft removed last valid preview");
    app(h,Event::WorkshopTool(Some(WorkshopTool::Diagnostics)),c).await?;click(h,"-ws-diag-next",c).await?;
    let idx=invalid["diagnostics"].as_array().unwrap().iter().rposition(|d|d["location"]["source"]=="draft").unwrap();
    click(h,&format!("-ws-locate-{idx}"),c).await?;
    let selected=field(h,"-ws-raw-css",c)?;let expected=raw.rfind('@').unwrap();let expected=raw[..expected].encode_utf16().count();
    anyhow::ensure!(selected["focused"]==true&&selected["selected"]=="@"&&selected["range"][0]==expected&&selected["selectionVisible"]==true,"wrong draft location {selected}");
    shot(h,out,"draft-located",c)?;let fixed="/* 已修正 😀 */\n.control-btn.notification-btn { background-color: #15647a !important; }";
    enter(h,"-ws-raw-css",fixed,true,c)?;wait(h,c,"repair preview",|v|v["css"]==fixed&&v["errors"]==0&&v["preview"].as_str().is_some_and(|s|s.contains("#15647a"))).await?;
    app(h,Event::WorkshopSaveNow,c).await?;
    let disk=rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{id}.json"));let saved:WorkshopProject=serde_json::from_slice(&fs::read(disk)?)?;anyhow::ensure!(saved.css==fixed);
    app(h,Event::WorkshopToggleLivePreview(true),c).await?;
    wait(h,c,"applied trial",|v|v["trial"]==true&&v["runtimeCss"].as_str().is_some_and(|s|s.contains("#15647a"))).await?;
    shot(h,out,"trial",c)?;app(h,Event::WorkshopToggleLivePreview(false),c).await?;
    app(h,Event::WorkshopApply,c).await?;
    let applied_path=rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{id}.applied.json"));
    wait(h,c,"resident theme",|v|applied_path.is_file()&&v["trial"]==false&&v["runtimeCss"].as_str().is_some_and(|s|s.contains("#15647a"))).await?;
    let applied:WorkshopProject=serde_json::from_slice(&fs::read(applied_path)?)?;
    anyhow::ensure!(applied.css==fixed,"applied project lost authored CSS");
    let other=twilight_theme::create_workshop_template(format!("ws-{}",uuid::Uuid::new_v4()),"minimal")?;
    app(h,Event::WorkshopImported(Ok(other)),c).await?;
    wait(h,c,"left saved project",|v|v["id"]!=id&&v["css"]!=fixed).await?;
    dispatch(h,AppEvent::AppearancePreset(format!("workshop:{id}")),c).await?;
    wait(h,c,"reloaded saved project",|v|v["id"]==id&&v["css"]==fixed).await?;app(h,Event::WorkshopTool(Some(WorkshopTool::Css)),c).await?;
    anyhow::ensure!(field(h,"-ws-raw-css",c)?["text"]==fixed);shot(h,out,"reopened",c)?;
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"complete":true,"base":ro,"draft":selected,"css":fixed,"persisted":true,"applied":true,"retainedPreview":true,"trial":true,"errorCount":invalid["errors"]}))?)?;
    Ok(())
}
