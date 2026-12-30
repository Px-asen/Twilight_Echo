//! Two staged file selections, exercised with real controls; only the OS picker response is supplied.
use super::*;
use std::{path::Path,time::Instant};
fn state(h:H,c:&mut AsyncApp)->anyhow::Result<Value>{Ok(h.update(c,|a,_,cx|a.external_import.read(cx).choice_probe_state())?)}
async fn until(h:H,c:&mut AsyncApp,label:&str,f:impl Fn(&Value)->bool)->anyhow::Result<Value>{
    let now=Instant::now();loop{c.update_window(h.into(),|_,w,cx|{w.refresh();w.draw(cx).clear(cx);})?;
        let s=state(h,c)?;if f(&s){return Ok(s)}
        anyhow::ensure!(now.elapsed()<Duration::from_secs(8),"{label}: {s}");c.background_executor().timer(Duration::from_millis(40)).await;}
}
async fn press(h:H,c:&mut AsyncApp,id:&str)->anyhow::Result<()>{
    let start=Instant::now();loop{
        c.update_window(h.into(),|_,w,cx|{w.refresh();w.draw(cx).clear(cx);})?;
        let live=h.update(c,|app,w,cx|{
            let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|x|x.first()).copied();
            let Some(b)=b else{return false};let y=b[1]+b[3]/2.;
            if (39.0..689.).contains(&y){return true}
            let scroll=app.external_import.read(cx).probe_scroll();let off=scroll.offset();
            scroll.set_offset(point(off.x,off.y-px(y-365.)));w.refresh();false
        })?;
        if live {
            if id=="import-mapping" {
                // Focus by a cancelled pointer press; a single completed Space must toggle
                // the disclosure once, not toggle on both key down and synthetic click.
                c.update_window(h.into(),|_,w,cx|{
                    let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements[id][0];
                    let p=point(px(b[0]+b[2]*0.5),px(b[1]+b[3]*0.5));let away=point(px(4.),px(4.));
                    w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:p,..Default::default()}),cx);
                    w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),cx);
                    w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:away,pressed_button:Some(MouseButton::Left),..Default::default()}),cx);
                    w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position:away,button:MouseButton::Left,click_count:1,..Default::default()}),cx);
                })?;
                keys(h,"space",None,c)?;until(h,c,"Space opened CSV mapping",|s|s["columnsOpen"]==true).await?;
                return Ok(())
            }
            return hit(h,id,MouseButton::Left,c).await
        }
        anyhow::ensure!(start.elapsed()<Duration::from_secs(5),"unreachable {id}: {}",state(h,c)?);c.background_executor().timer(Duration::from_millis(40)).await;
    }
}
async fn open(h:H,c:&mut AsyncApp)->anyhow::Result<()>{
    press(h,c,"pl-import-ext-btn").await?;until(h,c,"opened",|s|s["active"]==true && s["busy"]==false).await?;Ok(())
}
async fn pick(h:H,c:&mut AsyncApp,p:&Path)->anyhow::Result<()>{
    let f=p.to_owned();h.update(c,|a,_,cx|a.external_import.update(cx,|v,_|v.supply_probe_file(f)))?;
    press(h,c,"import-tab-file").await?;press(h,c,"import-file").await?;until(h,c,"picked",|s|s["busy"]==false && s["id"].is_string()).await?;Ok(())
}
async fn choice(h:H,c:&mut AsyncApp,key:&str,n:usize)->anyhow::Result<()>{
    press(h,c,&format!("imp-select-{key}-trigger")).await?;until(h,c,"choices open",|s|s["menu"]==key).await?;
    press(h,c,&format!("imp-select-{key}-opt-{n}")).await?;until(h,c,"choice complete",|s|s["menu"]=="" && s["busy"]==false).await?;Ok(())
}
async fn reopen(h:H,c:&mut AsyncApp)->anyhow::Result<Value>{
    press(h,c,"import-later").await?;until(h,c,"closed",|s|s["active"]==false).await?;open(h,c).await?;state(h,c)
}
async fn replay(h:H,c:&mut AsyncApp,op:&'static str,arg:Value)->anyhow::Result<Result<Value,String>>{
    let svc=h.update(c,|a,_,cx|a.external_import.read(cx).service().unwrap())?;
    Ok(c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{svc.act(op,arg).await})).await?)
}
pub(in crate::app_controller::manual_members_probe) async fn run(h:H,out:&Path,rt:&Arc<TwilightRuntime>,c:&mut AsyncApp)->anyhow::Result<()>{
    let xml=out.join("library.xml");let csv=out.join("columns.csv");
    fs::write(&xml,include_bytes!("../../../scripts/fixtures/import-choices-library.xml"))?;fs::write(&csv,include_bytes!("../../../scripts/fixtures/import-choices-columns.csv"))?;
    h.update(c,|a,w,cx|{crate::capture::present_motion_fixture(w,1264.,727.)?;a.navigate_page_root("playlists",true,cx);Ok::<_,anyhow::Error>(())})??;
    crate::app_controller::navigation_motion_probe::resize(h,1264.,727.,c).await?;
    if h.update(c,|a,_,cx|a.shell.read(cx).model.menu_open)?{hit(h,"tb-menu",MouseButton::Left,c).await?;}
    open(h,c).await?;
    h.update(c, |a,_,cx| a.external_import.update(cx, |v,cx| v.probe_import_failure(true,cx)))?;
    until(h,c,"cooldown drawn",|_|true).await?;
    photo(h,c,out,"import-cooldown")?;
    press(h,c,"import-error-details").await?;
    photo(h,c,out,"import-technical-details")?;
    press(h,c,"import-error-details").await?;
    h.update(c, |a,_,cx| a.external_import.update(cx, |v,cx| v.probe_import_failure(false,cx)))?;
    pick(h,c,&xml).await?;let initial=state(h,c)?;choice(h,c,"apple-playlist",1).await?;
    let picked=until(h,c,"Side B selected",|s|s["name"]=="Side B" && s["rows"].as_array().is_some_and(|v|v.len()==2)).await?;
    let stale_edit=replay(h,c,"configure",json!({"id":initial["id"],"revision":initial["revision"],"editLease":initial["lease"],"playlistIndex":0})).await?.unwrap_err();
    anyhow::ensure!(stale_edit.contains("更新"),"{stale_edit}");
    let resumed=reopen(h,c).await?;
    let closed_edit=replay(h,c,"configure",json!({"id":picked["id"],"revision":picked["revision"],"editLease":picked["lease"],"playlistIndex":0})).await?.unwrap_err();
    anyhow::ensure!(closed_edit.contains("替换"),"{closed_edit}");
    anyhow::ensure!(resumed["id"]==picked["id"] && resumed["playlist"]==1 && resumed["configuration"]["playlistIndex"]==1 && resumed["rows"][0]["original"]["title"]=="Encore");
    photo(h,c,out,"apple-resumed")?;press(h,c,"import-save").await?;
    until(h,c,"Apple save",|s|s["active"]==false).await?;
    let db=rt.app().db();let target=personal::list_playlists(db)?.into_iter().find(|p|p.name=="Side B").ok_or_else(||anyhow::anyhow!("saved playlist missing"))?;
    let document=db::external_import::document(db,&target.id)?;let occurrences=document["imported"]["entries"].as_array().unwrap();
    anyhow::ensure!(occurrences.len()==2 && occurrences[0]["entryId"]!=occurrences[1]["entryId"] && occurrences.iter().all(|e|e["original"]["title"]=="Encore"));
    anyhow::ensure!(document["imported"]["expectedTotal"]==2,"selected playlist total must follow its members");
    h.update(c,|a,_,cx|a.navigate_page_root("playlists",true,cx))?;open(h,c).await?;pick(h,c,&csv).await?;press(h,c,"import-mapping").await?;
    choice(h,c,"map-artist",3).await?;
    let invalid=until(h,c,"repairable mapping error",|s|s["error"].as_str().is_some_and(|e|e.contains("歌名或路径"))).await?;
    anyhow::ensure!(invalid["draft"]==true && invalid["mapping"]["artist"]==2 && invalid["configuration"]["columns"].is_null());photo(h,c,out,"csv-invalid")?;
    choice(h,c,"map-title",1).await?;until(h,c,"mapping retry",|s|s["draft"]==false && s["rows"][0]["original"]["artist"]=="Mira").await?;
    let resumed_csv=reopen(h,c).await?;anyhow::ensure!(resumed_csv["mapping"]==json!({"title":0,"artist":2}));
    press(h,c,"import-mapping").await?;photo(h,c,out,"csv-resumed")?;choice(h,c,"map-title",2).await?;
    let done=until(h,c,"CSV remapped",|s|s["rows"][0]["original"]["title"]=="Version Red"&&s["rows"][1]["original"]["title"]=="Version Blue").await?;
    anyhow::ensure!(done["rows"][0]["original"]["artist"]=="Mira" && done["rows"][1]["original"]["artist"]=="Nils");photo(h,c,out,"csv-remapped")?;
    press(h,c,"import-discard").await?;until(h,c,"draft discarded",|s|s["id"].is_null() && s["busy"]==false).await?;
    anyhow::ensure!(db::external_import::imported_ids(db)?.as_array().is_some_and(|x|x.len()==1));
    // Picking the identical file again is a different document, even when its names,
    // rows and numeric revision happen to match. A late command cannot edit either.
    pick(h,c,&xml).await?;let once=state(h,c)?;pick(h,c,&xml).await?;let twice=state(h,c)?;
    anyhow::ensure!(once["id"]!=twice["id"] && once["lease"]!=twice["lease"]);
    let replaced=replay(h,c,"configure",json!({"id":once["id"],"revision":once["revision"],"editLease":once["lease"],"playlistIndex":1})).await?.unwrap_err();
    anyhow::ensure!(replaced.contains("替换"),"{replaced}");
    for stage in [&once,&twice]{
        let actual=replay(h,c,"status",json!({"id":stage["id"]})).await?.map_err(anyhow::Error::msg)?;
        anyhow::ensure!(actual["preview"]["name"]=="Side A" && actual["configuration"]["playlistIndex"].is_null());
    }
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"apple":resumed,"persisted":document,"rejected":{"priorEdit":stale_edit,"priorVisit":closed_edit,"sameFilePickedAgain":replaced},"invalid":invalid,"resumedCsv":resumed_csv,"remapped":done}))?)?;Ok(())
}
