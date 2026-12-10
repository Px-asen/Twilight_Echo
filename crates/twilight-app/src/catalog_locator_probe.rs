//! Observe shared SongList scroll controls in a visible, nonforeground window with a disposable queue.
use super::*;
use std::{path::Path,time::Instant};
pub(in crate::app_controller::manual_members_probe) fn seed(rt:&TwilightRuntime,profile:&Path)->anyhow::Result<()>{
    let base=profile.join("music/a1.wav");let mut rows=Vec::new();
    for i in 0..650{let path=profile.join(format!("locate-{i:03}.wav"));fs::hard_link(&base,&path)?;
        rows.push(TrackInput{id:format!("nav-{i}"),title:format!("{} {i:03}",if i%2==1{"LocMira"}else{"LocSolo"}),artist:"Locator".into(),album:"Scope".into(),source:"local".into(),file_path:path.to_string_lossy().into_owned(),duration:183.,..Default::default()});}
    library::upsert_tracks(rt.app().db(),&rows)?;
    rt.app().playback().load_tracks(&["nav-425","nav-35"].map(|id|db::queue::QueueInsertItem{track_id:id.into(),snapshot_json:None}),0,twilight_core::PlaybackOrderMode::ListLoop,"library",false)?;
    rt.app().update_settings(|s|{s.motion_preference=twilight_core::MotionPreference::Off;s.track_activation_mode=twilight_core::TrackActivationMode::DoubleClick;})?;Ok(())
}
fn snap(cx:&App)->Value{
    cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("catalog-locator-state").and_then(|s|serde_json::from_str(s).ok()).unwrap_or_default()
}
async fn y(h:H,c:&mut AsyncApp,n:f32)->anyhow::Result<()>{
    h.update(c,|a,w,cx|{a.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(point(px(0.),px(-n)));w.refresh();})?;
    wait(h,c,"offset",|_,cx|snap(cx)["offset"].as_f64().is_some_and(|v|(v-n as f64).abs()<1.)).await
}
/// Focus the actual control without activating it: press, move outside, release.
fn focus(h:H,id:&str,c:&mut AsyncApp)->anyhow::Result<()>{
    c.update_window(h.into(),|_,w,cx|{
        let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|b|b.first()).ok_or_else(||anyhow::anyhow!("missing {id}"))?;
        let p=point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.));let outside=point(px(65.),px(44.));
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:p,..Default::default()}),cx);
        w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{button:MouseButton::Left,position:p,click_count:1,..Default::default()}),cx);
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:outside,pressed_button:Some(MouseButton::Left),..Default::default()}),cx);
        w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{button:MouseButton::Left,position:outside,click_count:1,..Default::default()}),cx);
        Ok::<_,anyhow::Error>(())
    })??;Ok(())
}
async fn query(h:H,text:&str,c:&mut AsyncApp)->anyhow::Result<()>{
    hit(h,"catalog-search-input",MouseButton::Left,c).await?;keys(h,"ctrl-a",None,c)?;keys(h,"a",Some(text),c)?;
    wait(h,c,text,|a,cx|a.local_pages.read(cx).model.search_query==text).await
}
fn selection(h:H,c:&mut AsyncApp)->anyhow::Result<(usize,Vec<(usize,usize)>,u64)>{
    Ok(h.update(c,|a,_,cx|{let s=&a.local_pages.read(cx).selection;(s.selected_count(),s.selected_ranges.clone(),s.lease_id)})?)
}
async fn click_locate(h:H,c:&mut AsyncApp,key:&'static str)->anyhow::Result<Value>{
    wait(h,c,"offscreen target",|_,cx|snap(cx)["locate"].is_number()).await?;
    let before=h.update(c,|_,_,cx|snap(cx))?;
    focus(h,"catalog-locate",c)?;keys(h,key,None,c)?;
    wait(h,c,"centered current row",|_,cx|{let v=snap(cx);v["locate"].is_null() && (v["offset"].as_f64().unwrap_or(0.)-before["locate"].as_f64().unwrap()).abs()<1.5}).await?;
    Ok(h.update(c,|_,_,cx|snap(cx))?)
}
pub(in crate::app_controller::manual_members_probe) async fn run(h:H,out:&Path,rt:&Arc<TwilightRuntime>,c:&mut AsyncApp)->anyhow::Result<()>{
    let pb=rt.app().playback();let before=pb.snapshot().window.unwrap().queue;
    h.update(c,|app,w,cx|{crate::capture::present_motion_fixture(w,1264.,727.)?;app.navigate_page_root("allSongs",true,cx);Ok::<_,anyhow::Error>(())})??;
    crate::app_controller::navigation_motion_probe::resize(h,1264.,727.,c).await?;
    if h.update(c,|a,_,cx|a.shell.read(cx).model.menu_open)?{hit(h,"tb-menu",MouseButton::Left,c).await?;}
    wait(h,c,"initial current",|_,cx|snap(cx)["locate"].is_number()).await?;
    if std::env::var_os("TWILIGHT_GPUI_LOCATOR_FX_ONLY").is_some(){return reveal(h,out,rt,c).await;}
    let start=h.update(c,|_,_,cx|snap(cx))?;
    hit(h,"sl-row-0",MouseButton::Left,c).await?;keys(h,"space",None,c)?;wait(h,c,"selected single row",|a,cx|a.local_pages.read(cx).selection.selected_count()==1).await?;let selected=selection(h,c)?;
    let threshold=(start["host"][3].as_f64().unwrap()*0.5).clamp(240.,420.).ceil() as f32;
    y(h,c,threshold-1.).await?;anyhow::ensure!(h.update(c,|_,_,cx|snap(cx)["top"]==false)?);
    y(h,c,threshold).await?;wait(h,c,"two slots",|_,cx|snap(cx)["top"]==true && snap(cx)["locate"].is_number()).await?;
    let slots=h.update(c,|_,_,cx|{let m=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;json!([m.get("catalog-top"),m.get("catalog-locate")])})?;
    anyhow::ensure!((slots[1][0][1].as_f64().unwrap()-slots[0][0][1].as_f64().unwrap()-56.).abs()<1.);photo(h,c,out,"two-slots")?;
    let center=click_locate(h,c,"enter").await?;anyhow::ensure!(selected==selection(h,c)?);photo(h,c,out,"centered")?;
    y(h,c,0.).await?;query(h,"LocSolo",c).await?;wait(h,c,"filtered target absent",|a,cx|a.local_pages.read(cx).library_rows.as_ref().is_some_and(|v|v.total==325) && snap(cx)["anchor"].is_null()).await?;
    query(h,"LocMira",c).await?;let filtered=click_locate(h,c,"space").await?;photo(h,c,out,"filtered")?;
    h.update(c,|a,_,cx|{a.handle_local_action(LocalPagesAction::SetCatalogView(twilight_pages::local_pages::AlbumViewChange::Direction(db::library::SortDirection::Desc)),cx);})?;
    y(h,c,0.).await?;let sorted=click_locate(h,c,"enter").await?;anyhow::ensure!(filtered["anchor"]!=sorted["anchor"],"sort failed to re-anchor");
    let mut traces=serde_json::Map::new();
    for (tier,label) in [(twilight_core::MotionPreference::Full,"full"),(twilight_core::MotionPreference::Reduced,"reduced"),(twilight_core::MotionPreference::Off,"off")]{
        rt.app().update_settings(|s|s.motion_preference=tier)?;h.update(c,|a,_,cx|a.sync_shell_chrome(cx))?;
        y(h,c,1600.).await?;wait(h,c,"return shown",|_,cx|snap(cx)["top"]==true).await?;
        focus(h,"catalog-top",c)?;keys(h,"enter",None,c)?;
        let clock=Instant::now();let mut samples=vec![(0.,1600.)];
        loop{let n=h.update(c,|a,_,cx|-a.local_pages.read(cx).table_scroll.0.borrow().base_handle.offset().y.as_f32())?;
            samples.push((clock.elapsed().as_secs_f32()*1000.,n));if n<0.1{break}
            anyhow::ensure!(clock.elapsed()<Duration::from_secs(5),"return failed {label}: {samples:?}");c.background_executor().timer(Duration::from_millis(14)).await;}
        if label=="full"{anyhow::ensure!(samples.iter().any(|(_,v)|*v>1.&&*v<1599.),"no intermediate painted frame: {samples:?}");}
        else{anyhow::ensure!(!samples.iter().any(|(_,v)|*v>1.&&*v<1599.));}
        traces.insert(label.into(),json!(samples));
    }
    let after=pb.snapshot().window.unwrap().queue;anyhow::ensure!(before==after);
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"start":start,"slots":slots,"threshold":threshold,"center":center,"filtered":filtered,"sorted":sorted,"motion":traces,"selectionPreserved":true,"queue":after.id}))?)?;Ok(())
}

/// Passive reads of the rendered control; screenshot the actual partial frame once per tier.
async fn reveal(h:H,out:&Path,rt:&TwilightRuntime,c:&mut AsyncApp)->anyhow::Result<()>{
    let mut results=serde_json::Map::new();
    for (tier,label) in [(twilight_core::MotionPreference::Full,"full"),(twilight_core::MotionPreference::Reduced,"reduced"),(twilight_core::MotionPreference::Off,"off")]{
        rt.app().update_settings(|s|s.motion_preference=tier)?;h.update(c,|a,w,cx|{a.sync_shell_chrome(cx);w.refresh()})?;
        for (state,to) in [("enter",860.),("leave",0.)]{
            h.update(c,|a,w,cx|{a.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(point(px(0.),px(-to)));w.refresh()})?;
            let clock=Instant::now();let mut samples=Vec::new();let mut seen=false;
            loop {
                let v=h.update(c,|_,_,cx|cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("catalog-top-presentation").and_then(|s|serde_json::from_str::<Value>(s).ok()).unwrap_or_default())?;
                let alpha=v["alpha"].as_f64().unwrap_or(0.);let size=v["size"].as_f64().unwrap_or(40.);
                let partial=alpha>0.02 && alpha<0.98;
                if partial && !seen && state=="enter"{photo(h,c,out,&format!("{label}-enter-mid"))?;}
                seen|=partial;samples.push(json!([clock.elapsed().as_millis(),alpha,size,v["dy"]]));
                if clock.elapsed()>=Duration::from_millis(380){break}
                c.background_executor().timer(Duration::from_millis(12)).await;
            }
            let last=samples.last().unwrap()[1].as_f64().unwrap();
            anyhow::ensure!((last-if state=="enter"{1.}else{0.}).abs()<0.01,"{label} {state} did not settle: {samples:?}");
            anyhow::ensure!(seen==(label!="off"),"{label} {state} opacity: {samples:?}");
            if label=="full" {anyhow::ensure!(samples.iter().any(|v|v[2].as_f64().is_some_and(|s|s>36.8&&s<39.99)));}
            else{anyhow::ensure!(samples.iter().all(|v|v[2].as_f64().unwrap()==40.));}
            results.insert(format!("{label}-{state}"),json!(samples));
        }
    }
    fs::write(out.join("reveal.json"),serde_json::to_vec_pretty(&json!({"passed":true,"presentations":results}))?)?;Ok(())
}
