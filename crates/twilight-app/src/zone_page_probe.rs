//! Main-window zone controls against isolated loopback receivers and a private profile.
use super::*;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
use twilight_shell::hub_pages::ZonesAction as A;
#[path = "../../twilight-core/tests/support/zone_receiver.rs"]
mod local;
type H = WindowHandle<TwilightDesktopApp>;

fn draw(h:H,c:&mut AsyncApp)->anyhow::Result<Value>{
    c.update_window(h.into(),|_,w,c|{
        use windows::Win32::UI::WindowsAndMessaging::*;
        let hwnd=crate::capture::extract_window_hwnd(w).unwrap();
        anyhow::ensure!(w.is_visible()&&unsafe{IsWindowVisible(hwnd).as_bool()&&GetForegroundWindow()!=hwnd});
        c.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.clear();
        w.refresh();w.draw(c).clear(c);
        Ok::<_,anyhow::Error>(())
    })??;
    h.update(c,|a,w,c|{
        let audit=c.global::<twilight_ui::audit::NativeUiAudit>();
        let m=a.shared.lock().unwrap().zones.clone();
        let pending=a.event_queue.lock().unwrap_or_else(|e|e.into_inner()).len();
        Ok::<_,anyhow::Error>(json!({"zones":m,"pendingEvents":pending,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],
            "motion":audit.values.get("zones-dialog-motion").and_then(|s|serde_json::from_str::<Value>(s).ok()),
            "rects":audit.elements.iter().filter(|(k,_)|k.starts_with("zone-")||k.starts_with("grp-")).collect::<std::collections::BTreeMap<_,_>>()}))
    })?
}
async fn ready(h:H,c:&mut AsyncApp)->anyhow::Result<Value>{
    for _ in 0..100 {
        c.background_executor().timer(Duration::from_millis(25)).await;
        let s=draw(h,c)?;
        if s["zones"]["ready"]==true&&s["zones"]["busy"]==false&&s["pendingEvents"]==0 {return Ok(s)}
    }
    anyhow::bail!("zones did not settle")
}
fn action(h:H,a:A,c:&mut AsyncApp)->anyhow::Result<()>{h.update(c,|v,_,_|push_event(&v.event_queue,AppEvent::Zones(a)))?;Ok(())}
fn text(h:H,id:&str,value:&str,c:&mut AsyncApp)->anyhow::Result<()>{
    c.update_window(h.into(),|_,w,c|{
        let e=c.global::<twilight_ui::audit::NativeUiAudit>().text_inputs.iter().find_map(|(k,e)|k.ends_with(id).then(||e.upgrade()).flatten()).ok_or_else(||anyhow::anyhow!("missing {id}"))?;
        e.update(c,|e,c|{let n=e.text_length_utf16(w,c).unwrap();e.focus_native_range(0..n,w,c);e.replace_text_in_range(Some(0..n),value,w,c);});
        Ok::<_,anyhow::Error>(())
    })??;Ok(())
}
async fn press(h:H,id:&str,c:&mut AsyncApp)->anyhow::Result<()>{
    for _ in 0..16 {
        let s=draw(h,c)?;
        let b=s["rects"][id][0].as_array().ok_or_else(||anyhow::anyhow!("missing {id}"))?;
        let p=point(px((b[0].as_f64().unwrap()+b[2].as_f64().unwrap()/2.)as f32),px((b[1].as_f64().unwrap()+b[3].as_f64().unwrap()/2.)as f32));
        let height=s["viewport"][1].as_f64().unwrap()as f32;
        let modal=!s["zones"]["activeDialog"].is_null();
        if p.y.as_f32() < (if modal {32.} else {45.}) || p.y.as_f32() > height - (if modal {32.} else {100.}) {
            c.update_window(h.into(),|_,w,c|w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position:point(px(440.),px(400.)),delta:ScrollDelta::Pixels(point(px(0.),px(if p.y.as_f32()<45.{380.}else{-380.}))),..Default::default()}),c))?;
            c.background_executor().timer(Duration::from_millis(25)).await;continue;
        }
        c.update_window(h.into(),|_,w,c|{
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:p,..Default::default()}),c);
            w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),c);
            w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),c);
        })?;return Ok(())
    }
    anyhow::bail!("could not reveal {id}")
}
fn shot(h:H,out:&Path,name:&str,c:&mut AsyncApp)->anyhow::Result<()>{
    let state=draw(h,c)?;
    fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&state)?)?;
    c.update_window(h.into(),|_,w,_|->anyhow::Result<()>{w.render_to_image()?.save(out.join(format!("{name}.png")))?;Ok(())})??;Ok(())
}
async fn frames(h:H,out:&Path,name:&str,c:&mut AsyncApp)->anyhow::Result<Vec<Value>>{
    let start=Instant::now();let mut frames=vec![];let mut captured=false;
    loop {
        let mut s=draw(h,c)?;s["ms"]=json!(start.elapsed().as_secs_f64()*1000.);
        if !captured && s["motion"]["pose"][0].as_f64().is_some_and(|v|v>0.15&&v<0.85){shot(h,out,&format!("{name}-middle"),c)?;captured=true;}
        frames.push(s);
        if start.elapsed()>Duration::from_millis(280){break}
        c.background_executor().timer(Duration::from_millis(8)).await;
    }
    Ok(frames)
}
async fn dialog(h:H,out:&Path,name:&str,button:&str,c:&mut AsyncApp)->anyhow::Result<Value>{
    press(h,button,c).await?;let enter=frames(h,out,&format!("{name}-enter"),c).await?;
    anyhow::ensure!(enter.iter().any(|s|s["motion"]["pose"][0].as_f64().is_some_and(|v|v>0.&&v<1.)),"{name}: missing entry");
    shot(h,out,name,c)?;
    press(h,"zone-dialog-close",c).await?;let leave=frames(h,out,&format!("{name}-leave"),c).await?;
    anyhow::ensure!(leave.iter().any(|s|s["motion"]["retained"].as_u64().is_some_and(|v|v==2)&&s["motion"]["pose"][0].as_f64().is_some_and(|v|v>0.&&v<1.)),"{name}: missing retained exit");
    anyhow::ensure!(leave.last().unwrap()["motion"]["id"].is_null());
    Ok(json!({"enter":enter,"leave":leave}))
}
fn top(h:H,c:&mut AsyncApp)->anyhow::Result<()>{c.update_window(h.into(),|_,w,c|w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position:point(px(440.),px(400.)),delta:ScrollDelta::Pixels(point(px(0.),px(10000.))),..Default::default()}),c))?;Ok(())}

pub fn start(h:H,rt:Arc<TwilightRuntime>,out:PathBuf,done:Arc<Mutex<Option<anyhow::Result<()>>>>,cx:&mut App){
    cx.spawn(async move|c|{
        let result=async {
            rt.app().update_settings(|s|s.motion_preference=twilight_core::MotionPreference::Full)?;
            let covers=crate::seed::TourCoverAssets::generate_in(&out.join("covers"))?;
            let wav=out.join("zone-preview.wav");local::silence(&wav);
            let tracks=(0..12).map(|i|TrackInput{id:format!("zone-proof-{i:02}"),file_key:format!("zone-proof-{i:02}"),title:format!("声区验收 {i:02}"),artist:"Twilight Echo".into(),album:"房间之间".into(),file_path:wav.to_string_lossy().into(),source:"local".into(),duration:4.,sample_rate:Some(48000),bits_per_sample:Some(16),channels:Some(2),codec:"WAV".into(),cover_ref:Some(covers.blue_uri.clone()),..Default::default()}).collect::<Vec<_>>();
            upsert_tracks(rt.app().db(),&tracks)?;
            let runtime=rt.clone();let root=out.clone();
            let (mut sa,mut sb,za,zb)=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{
                let a=local::server(&root,"书房",local::MemoryReceiver::new(true)).await;
                let b=local::server(&root,"客厅",local::MemoryReceiver::new(true)).await;
                let za=runtime.create_zone("书房",Some(&a.uri_for_host("127.0.0.1").to_uri_string())).await?.zone_id;
                let zb=runtime.create_zone("客厅",Some(&b.uri_for_host("127.0.0.1").to_uri_string())).await?.zone_id;
                let scene:twilight_core::tae::DspScene=serde_json::from_value(json!({"id":"zone-soft","name":"夜间聆听","enabled":true,"graph":{"version":1,"enabled":true,"nodes":[{"id":"room-eq","type":"equalizer","enabled":true,"params":{"mode":"parametric","preampDb":-3.5,"bands":[{"frequency":1000,"gain":-2,"q":0.7,"filterType":"peak","enabled":true}]}}]}}))?;
                runtime.zone_dsp_set_scenes(&za,vec![scene],None).await?;
                runtime.select_zone(&za).await?;
                Ok::<_,anyhow::Error>((a,b,za,zb))
            })).await??;
            h.update(c,|a,w,c|{a.set_active_tool(None,c);a.navigate_to_page("zones",c);crate::capture::present_motion_fixture(w,1264.,850.)})??;
            navigation_motion_probe::resize(h,1264.,850.,c).await?;
            ready(h,c).await?;shot(h,&out,"wall-empty",c)?;
            let mut dialogs=serde_json::Map::new();
            dialogs.insert("create".into(),dialog(h,&out,"create","zone-create-white",c).await?);
            press(h,"zone-queue-open-btn",c).await?;ready(h,c).await?;
            text(h,"zone-queue-search-input","声区验收",c)?;ready(h,c).await?;shot(h,&out,"queue-expanded",c)?;
            press(h,"zone-queue-load-btn",c).await?;let loaded=ready(h,c).await?;
            anyhow::ensure!(loaded["zones"]["queueLoaderTarget"].is_null()&&loaded["zones"]["queueSearchInput"]==""&&loaded["zones"]["zoneDetails"][&za]["queueTotal"]==12,"queue did not close and clear: {loaded}");
            shot(h,&out,"queue-loaded",c)?;
            dialogs.insert("connect".into(),dialog(h,&out,"connect","zone-connect-open-btn",c).await?);
            dialogs.insert("remove".into(),dialog(h,&out,"remove","zone-remove-open-btn",c).await?);
            dialogs.insert("handoff".into(),dialog(h,&out,"handoff","zone-handoff-btn",c).await?);
            top(h,c)?;ready(h,c).await?;press(h,"zone-pp-1",c).await?;ready(h,c).await?;c.background_executor().timer(Duration::from_millis(450)).await;shot(h,&out,"wall-playing",c)?;
            press(h,"zone-pp-1",c).await?;ready(h,c).await?;c.background_executor().timer(Duration::from_millis(450)).await;shot(h,&out,"wall-paused",c)?;
            press(h,"zone-dsp-master",c).await?;let disabled=ready(h,c).await?;
            anyhow::ensure!(disabled["zones"]["zoneDetails"][&za]["dsp"]["dspEnabled"]==false);
            press(h,"zone-dsp-master",c).await?;ready(h,c).await?;
            press(h,"zone-dsp-scene-1",c).await?;let chosen=ready(h,c).await?;
            anyhow::ensure!(chosen["zones"]["zoneDetails"][&za]["dsp"]["activeSceneId"]=="zone-soft"&&chosen["zones"]["zoneDetails"][&za]["dsp"]["eqPreampDb"]==-3.5,"scene controls failed");
            shot(h,&out,"processing-scene",c)?;
            top(h,c)?;ready(h,c).await?;press(h,"zone-pp-1",c).await?;ready(h,c).await?;
            let runtime=rt.clone();let zid=za.clone();
            let facts=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{runtime.zone_signal_path(&zid).await})).await??;
            anyhow::ensure!(facts.facts["dsp"]["activeSceneId"]=="zone-soft"&&facts.nodes.iter().any(|n|n.id=="decode")&&facts.nodes.iter().any(|n|n.id=="src")&&facts.nodes.iter().any(|n|n.id=="buffer"),"missing native scene/signal observations");
            fs::write(out.join("signal-facts.json"),serde_json::to_vec_pretty(&facts)?)?;
            press(h,"zone-path-node-dsp",c).await?;ready(h,c).await?;shot(h,&out,"signal-path",c)?;
            top(h,c)?;ready(h,c).await?;press(h,"zone-pp-1",c).await?;ready(h,c).await?;
            press(h,"zone-dsp-scene-0",c).await?;let cleared=ready(h,c).await?;
            anyhow::ensure!(cleared["zones"]["zoneDetails"][&za]["dsp"]["activeSceneId"].is_null());
            top(h,c)?;ready(h,c).await?;
            dialogs.insert("compose".into(),dialog(h,&out,"compose","zone-compose",c).await?);
            press(h,"zone-compose",c).await?;frames(h,&out,"compose-again",c).await?;
            for (index,id) in [(1,&za),(2,&zb)] {
                let selected=draw(h,c)?;
                if !selected["zones"]["activeDialog"]["selected_member_ids"].as_array().is_some_and(|ids|ids.iter().any(|v|v==id)) {
                    press(h,&format!("zone-dlg-comp-member-{index}"),c).await?;ready(h,c).await?;
                }
            }
            press(h,"zone-dlg-submit",c).await?;let grouped=ready(h,c).await?;
            anyhow::ensure!(grouped["zones"]["syncGroups"].as_array().is_some_and(|g|g.len()==1),"compose failed: {grouped}");
            frames(h,&out,"compose-submit",c).await?;top(h,c)?;ready(h,c).await?;shot(h,&out,"group-wall",c)?;
            dialogs.insert("dissolve".into(),dialog(h,&out,"dissolve","zone-dissolve-open-btn",c).await?);
            navigation_motion_probe::resize(h,700.,850.,c).await?;top(h,c)?;ready(h,c).await?;shot(h,&out,"narrow",c)?;
            let runtime=rt.clone();let zid=za.clone();
            let preview=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{
                let group=runtime.list_sync_groups_detailed().await.remove(0);runtime.dissolve_sync_group(&group.id).await?;
                for _ in 0..7 {runtime.zone_transport(&zid,twilight_core::hub::ZoneTransportCommand::Next).await?;}
                runtime.zone_transport(&zid,twilight_core::hub::ZoneTransportCommand::Pause).await?;
                let full=runtime.list_zones().await;let wall=runtime.list_zones_for_wall().await;
                let full=full.zones.iter().find(|z|z.id==zid).unwrap();let wall=wall.zones.iter().find(|z|z.id==zid).unwrap();
                anyhow::ensure!(full.queue_items.len()==12 && wall.queue_index==Some(7) && wall.queue_items.len()==5 && wall.queue_items[0].track_id==full.queue_items[7].track_id);
                Ok::<_,anyhow::Error>(json!({"index":wall.queue_index,"preview":wall.queue_items,"fullCount":full.queue_items.len()}))
            })).await??;
            action(h,A::RefreshRemoteStatus,c)?;ready(h,c).await?;
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"dialogs":dialogs,"queuePreview":preview,"zoneIds":[za,zb],"actualQueueLoad":true,"viewport":[1264,850],"narrowViewport":[700,850]}))?)?;
            c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{sa.shutdown().await;sb.shutdown().await;})).await?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=shot(h,&out,"failure",c);}
        let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|c|c.quit());
    }).detach();
}

