//! Actual About dialogs, including source-timed entry/exit and focus return.
use super::*;
use gpui::{prelude::*, *};
use serde_json::Value;
use std::path::Path;
#[path="about_support_probe.rs"] mod support;

fn draw(h:H,c:&mut AsyncApp)->anyhow::Result<Value>{
    c.update_window(h.into(),|_,w,c|{
        let hwnd=crate::capture::extract_window_hwnd(w).unwrap();
        use windows::Win32::UI::WindowsAndMessaging::*;
        anyhow::ensure!(w.is_visible()&&unsafe{IsWindowVisible(hwnd).as_bool()&&GetForegroundWindow()!=hwnd});
        c.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.clear();
        w.refresh();w.draw(c).clear(c);
        let a=c.global::<twilight_ui::audit::NativeUiAudit>();
        let mut v=a.values.get("about-dialog-motion").and_then(|s|serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
        v["rects"]=json!(a.elements.iter().filter(|(k,_)|k.contains("about-")||k.contains("sponsor")||k.contains("qq-")).collect::<std::collections::BTreeMap<_,_>>());
        v["hover"]=json!(a.values.iter().filter(|(k,_)|k.starts_with("about-sponsor-entry-")||k.as_str()=="about-open-afdian").map(|(k,v)|(k,serde_json::from_str::<Value>(v).unwrap())).collect::<std::collections::BTreeMap<_,_>>());
        Ok::<_,anyhow::Error>(v)
    })?
}
fn key(h:H,value:&'static str,c:&mut AsyncApp)->anyhow::Result<()>{c.update_window(h.into(),|_,w,c|{
    let k=Keystroke::parse(value)?;w.dispatch_keystroke(k.clone(),c);w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent{keystroke:k}),c);Ok::<_,anyhow::Error>(())
})??;Ok(())}
async fn click(h:H,id:&str,c:&mut AsyncApp)->anyhow::Result<()>{
    for _ in 0..12{
        draw(h,c)?;
        let done=c.update_window(h.into(),|_,w,c|{
            let b=*c.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|v|v.first()).ok_or_else(||anyhow::anyhow!("missing {id}"))?;
            let p=point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.));
            let top=if id=="about-dialog-close"{0.}else{80.};
            let bottom=0.;
            if p.y<px(top)||p.y>w.viewport_size().height-px(bottom){
                w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position:point(px(760.),px(410.)),delta:ScrollDelta::Pixels(point(px(0.),if p.y<px(80.){px(420.)}else{px(-420.)})),..Default::default()}),c);return Ok(false);
            }
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:p,..Default::default()}),c);
            w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),c);
            w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),c);
            Ok::<_,anyhow::Error>(true)
        })??;
        if done{return Ok(())}c.background_executor().timer(Duration::from_millis(40)).await;
    }anyhow::bail!("could not reveal {id}")
}
async fn frames(h:H,c:&mut AsyncApp,out:&Path,name:&str)->anyhow::Result<Vec<Value>>{
    let start=std::time::Instant::now();let mut rows=vec![];let mut middle=false;
    loop{
        let mut s=draw(h,c)?;s["ms"]=json!(start.elapsed().as_secs_f64()*1000.);
        let hover_middle=s["hover"][name]["position"].as_f64().is_some_and(|a|a>0.12&&a<0.85);
        if !middle&&(s["pose"][0].as_f64().is_some_and(|a|a>0.12&&a<0.85)||hover_middle){
            c.update_window(h.into(),|_,w,_|->anyhow::Result<()>{w.render_to_image()?.save(out.join(format!("{name}-middle.png")))?;Ok(())})??;middle=true;
        }
        rows.push(s);if start.elapsed()>Duration::from_millis(310){break}c.background_executor().timer(Duration::from_millis(8)).await;
    }
    Ok(rows)
}
async fn hover(h:H,id:&str,c:&mut AsyncApp,out:&Path)->anyhow::Result<Vec<Value>> {
    c.update_window(h.into(),|_,w,c|w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:point(px(12.),px(12.)),..Default::default()}),c))?;
    frames(h,c,out,"hover-rest").await?;
    c.update_window(h.into(),|_,w,c|->anyhow::Result<()>{
        let b=c.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|v|v.first()).copied().ok_or_else(||anyhow::anyhow!("missing hover {id}"))?;
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.)),..Default::default()}),c);Ok(())
    })??;
    let rows=frames(h,c,out,id).await?;
    anyhow::ensure!(rows.iter().any(|v|v["hover"][id]["position"].as_f64().is_some_and(|p|p>0.&&p<1.)),"{id} missing hover motion");
    anyhow::ensure!(rows.last().unwrap()["hover"][id]["position"]==1.,"{id} hover did not settle");
    c.update_window(h.into(),|_,w,_|->anyhow::Result<()>{w.render_to_image()?.save(out.join(format!("{id}-hover.png")))?;Ok(())})??;
    Ok(rows)
}
pub(super) fn start(h:H,rt:Arc<TwilightRuntime>,out:PathBuf,done:Arc<Mutex<Option<anyhow::Result<()>>>>,cx:&mut App){
    cx.spawn(async move|c|{
        let result=async{
            if std::env::var_os("TWILIGHT_GPUI_ABOUT_SUPPORT_UI").is_some() {
                support::run(h,&rt,&out,c).await?;
                return Ok::<_,anyhow::Error>(());
            }
            h.update(c,|a,w,c|{a.set_active_tool(Some(TitleBarTool::Settings),c);let mut s=a.shared.lock().unwrap();s.settings_workspace.active_section=SettingsSectionKey::Updates;s.settings_workspace.appearance.motion_preference="full".into();crate::capture::present_motion_fixture(w,1264.,850.)})??;
            super::super::navigation_motion_probe::resize(h,1264.,850.,c).await?;
            for _ in 0..4{draw(h,c)?;c.background_executor().timer(Duration::from_millis(40)).await;}
            let mut results=serde_json::Map::new();
            for (name,button) in [("sponsor","settings-updates-sponsor-btn"),("list","settings-updates-sponsor-list-btn"),("qq","settings-updates-qq-btn")]{
                click(h,button,c).await?;let enter=frames(h,c,&out,&format!("{name}-enter")).await?;
                anyhow::ensure!(enter.iter().any(|v|v["pose"][0].as_f64().is_some_and(|a|a>0.&&a<1.)&&v["pose"][2].as_f64().is_some_and(|y|y>0.)),"{name} missing entry");
                let focus=h.update(c,|_,w,c|w.focused(c))?.ok_or_else(||anyhow::anyhow!("no dialog focus"))?;
                key(h,"tab",c)?;draw(h,c)?;if name!="sponsor"{anyhow::ensure!(h.update(c,|_,w,_|focus.is_focused(w))?,"Tab escaped {name}");}
                c.update_window(h.into(),|_,w,_|->anyhow::Result<()>{w.render_to_image()?.save(out.join(format!("{name}.png")))?;Ok(())})??;
                let hover=match name {"sponsor"=>hover(h,"about-open-afdian",c,&out).await?,"list"=>hover(h,"about-sponsor-entry-0",c,&out).await?,_=>vec![]};
                key(h,"escape",c)?;let leave=frames(h,c,&out,&format!("{name}-leave")).await?;
                anyhow::ensure!(leave.iter().any(|v|v["open"]==false&&v["retained"].as_u64().is_some_and(|n|n>0)&&v["pose"][0].as_f64().is_some_and(|a|a>0.&&a<1.)),"{name} no retained exit");
                anyhow::ensure!(leave.last().unwrap()["id"].is_null(),"{name} never unmounted");
                key(h,"enter",c)?;let reopened=frames(h,c,&out,&format!("{name}-keyboard")).await?;
                anyhow::ensure!(reopened.last().unwrap()["open"]==true,"{name} opener focus not restored");
                click(h,"about-dialog-close",c).await?;frames(h,c,&out,&format!("{name}-close")).await?;
                results.insert(name.into(),json!({"enter":enter,"leave":leave,"hover":hover,"keyboardReopen":true}));
            }
            for mode in ["reduced","off"]{
                h.update(c,|a,_,_|a.shared.lock().unwrap().settings_workspace.appearance.motion_preference=mode.into())?;
                click(h,"settings-updates-sponsor-list-btn",c).await?;let enter=frames(h,c,&out,mode).await?;
                anyhow::ensure!(!enter.iter().any(|v|v["pose"][0].as_f64().is_some_and(|a|a>0.01&&a<0.99)),"{mode} should snap per original CSS");
                key(h,"escape",c)?;let close=frames(h,c,&out,&format!("{mode}-close")).await?;anyhow::ensure!(close.last().unwrap()["id"].is_null());
                results.insert(mode.into(),json!({"enter":enter,"leave":close}));
            }
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"dialogs":results}))?)?;Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=c.update_window(h.into(),|_,w,_|->anyhow::Result<()>{w.render_to_image()?.save(out.join("failure.png"))?;Ok(())});}
        let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|c|c.quit());
    }).detach();
}
