//! Pointer navigation from filtered, scrolled collection pages on a private desktop.
use super::*;
use gpui::{prelude::*,*,EntityInputHandler};
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow,IsIconic,IsWindowVisible};
pub(super) async fn draw(h:H,cx:&mut AsyncApp)->anyhow::Result<()>{
    for _ in 0..2{cx.update_window(h.into(),|_,w,cx|{
        let hwnd=crate::capture::extract_window_hwnd(w).ok_or_else(||anyhow::anyhow!("missing HWND"))?;
        anyhow::ensure!(w.is_visible()&&unsafe{IsWindowVisible(hwnd).as_bool()&&!IsIconic(hwnd).as_bool()&&GetForegroundWindow()!=hwnd});
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.clear();
        w.refresh();w.draw(cx).clear(cx);Ok::<_,anyhow::Error>(())
    })??;cx.background_executor().timer(Duration::from_millis(50)).await;}Ok(())
}
fn report(h:H,cx:&mut AsyncApp)->anyhow::Result<Value>{
    Ok(h.update(cx,|a,_,cx|{
        let p=a.local_pages.read(cx);let m=&p.model;let g=m.collection_grid.as_ref();
        json!({"page":a.shell.read(cx).model.active_page_id,"section":format!("{:?}",m.detail_section),
            "display":format!("{:?}",m.song_display_mode),"query":m.search_query,"folder":m.curation.active_folder,
            "selected":p.selection.selected_count(),"gridOffset":f32::from(p.grid_scroll.0.borrow().base_handle.offset().y),
            "tableOffset":f32::from(p.table_scroll.0.borrow().base_handle.offset().y),
            "loading":g.is_some_and(|g|g.loading),"gridQuery":g.map(|g|&g.search),"back":format!("{:?}",a.history_back),"forward":format!("{:?}",a.history_forward)})
    })?)
}
async fn until(h:H,what:&str,cx:&mut AsyncApp,ok:impl Fn(&Value)->bool)->anyhow::Result<Value>{
    for _ in 0..50{draw(h,cx).await?;let v=report(h,cx)?;if ok(&v){return Ok(v)}}
    anyhow::bail!("{what} did not settle: {}",report(h,cx)?)
}
pub(super) fn click(h:H,id:&str,cx:&mut AsyncApp)->anyhow::Result<()>{pointer(h,id,false,cx)}
fn pointer(h:H,id:&str,select:bool,cx:&mut AsyncApp)->anyhow::Result<()>{
    cx.update_window(h.into(),|_,w,cx|{
        let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|b|b.first()).ok_or_else(||anyhow::anyhow!("missing {id}"))?;
        let pos=point(px(b[0]+if select{5.}else{b[2]/2.}),px(b[1]+b[3]/2.));
        let modifiers=Modifiers{control:select,..Default::default()};
        anyhow::ensure!(pos.y>px(8.)&&pos.y<w.viewport_size().height-px(54.),"clipped {id}");
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:pos,modifiers,..Default::default()}),cx);
        w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position:pos,modifiers,button:MouseButton::Left,click_count:1,..Default::default()}),cx);
        w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position:pos,modifiers,button:MouseButton::Left,click_count:1,..Default::default()}),cx);
        Ok::<_,anyhow::Error>(())
    })??;Ok(())
}
pub(super) fn scroll(h:H,dy:f32,cx:&mut AsyncApp)->anyhow::Result<()>{
    cx.update_window(h.into(),|_,w,cx|{w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position:point(px(670.),px(450.)),delta:ScrollDelta::Pixels(point(px(0.),px(dy))),..Default::default()}),cx);})?;Ok(())
}
fn card(h:H,prefix:&str,cx:&mut AsyncApp)->anyhow::Result<String>{
    Ok(cx.update_window(h.into(),|_,_,cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter()
       .filter(|(k,b)|k.starts_with(prefix)&&b.first().is_some_and(|b|b[1]>90.&&b[1]+b[3]<670.))
       .min_by(|a,b|a.1[0][1].total_cmp(&b.1[0][1])).map(|v|v.0.clone()))?
       .ok_or_else(||anyhow::anyhow!("no visible {prefix}"))?)
}
fn query(h:H,q:&str,cx:&mut AsyncApp)->anyhow::Result<()>{
    cx.update_window(h.into(),|_,w,cx|{
        let editor=cx.global::<twilight_ui::audit::NativeUiAudit>().text_inputs.get("sl-search").and_then(|e|e.upgrade()).ok_or_else(||anyhow::anyhow!("missing real search editor"))?;
        editor.update(cx,|e,cx|{let len=e.text_length_utf16(w,cx).unwrap_or(0);e.replace_text_in_range(Some(0..len),q,w,cx);});
        Ok::<_,anyhow::Error>(())
    })??;Ok(())
}
fn shot(h:H,out:&Path,name:&str,cx:&mut AsyncApp)->anyhow::Result<()>{
    cx.update_window(h.into(),|_,w,_|{w.render_to_image()?.save(out.join(format!("{name}.png")))?;Ok::<_,anyhow::Error>(())})??;
    fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&report(h,cx)?)?)?;Ok(())
}
pub(super) async fn run(h:H,out:&Path,rt:&TwilightRuntime,cx:&mut AsyncApp)->anyhow::Result<()>{
    h.update(cx,|_,w,_|crate::capture::present_motion_fixture(w,1264.,850.))??;
    super::super::navigation_motion_probe::resize(h,1264.,850.,cx).await?;
    draw(h,cx).await?;
    if h.update(cx,|a,_,cx|a.shell.read(cx).model.menu_open)?{click(h,"tb-menu",cx)?;draw(h,cx).await?;}
    let before_queue=rt.app().playback().snapshot().window;
    let mut rows=Vec::new();
    for (page,mode,q,prefix,detail) in [("albums","AlbumGrid","collection","sl-open-album:","AlbumDetail"),("artists","ArtistGrid","Ensemble","sl-artist-card-","ArtistDetail"),("folders","FolderGrid","","sl-folder-card-","Tracks")] {
        h.update(cx,|a,_,cx|a.navigate_to_page(page,cx))?;
        until(h,"grid",cx,|v|v["display"]==mode && (page=="folders"||v["loading"]==false)).await?;
        if !q.is_empty(){query(h,q,cx)?;until(h,"filtered",cx,|v|v["query"]==q&&v["gridQuery"]==q&&v["loading"]==false).await?;}
        scroll(h,-1050.,cx)?;let from=until(h,"scrolled",cx,|v|v["gridOffset"].as_f64().unwrap() < -400.).await?;
        let id=card(h,prefix,cx)?;shot(h,out,&format!("{page}-grid"),cx)?;click(h,&id,cx)?;
        until(h,"detail",cx,|v|v["section"]==detail&&v["display"]=="Table"&&v["query"]=="").await?;
        shot(h,out,&format!("{page}-detail"),cx)?;
        if page=="folders"{pointer(h,"sl-row-0",true,cx)?;until(h,"folder row selected",cx,|v|v["selected"]==1).await?;}
        // Use the title bar's Back, including for the folder detail.
        click(h,"tb-back",cx)?;let restored=until(h,"back to same grid",cx,|v|v["display"]==mode&&v["query"]==q && (page=="folders"||v["loading"]==false)).await?;
        let dy=(restored["gridOffset"].as_f64().unwrap()-from["gridOffset"].as_f64().unwrap()).abs();
        anyhow::ensure!(dy<=2.,"{page} lost grid position, before {from} after {restored}");
        shot(h,out,&format!("{page}-back"),cx)?;
        if page=="folders"{
            let advanced=h.update(cx,|a,w,cx|a.handle_browser_history(true,std::time::Instant::now(),w,cx))?;
            anyhow::ensure!(advanced);until(h,"forward to folder",cx,|v|v["folder"].is_string()&&v["display"]=="Table"&&v["selected"]==0).await?;
            click(h,"sl-folder-back",cx)?;until(h,"inline folder back",cx,|v|v["display"]==mode).await?;
        }
        rows.push(json!({"page":page,"card":id,"before":from,"after":restored}));
    }
    // ArchiveHome's album cards open details; the default Home gallery plays a
    // shelf queue instead. Test the real navigation entry, not the play control.
    h.update(cx,|a,_,cx|{a.apply_theme_and_menu(BuiltInThemePresetId::AuroraReference,ThemeMode::Light,false,cx);a.navigate_to_page("local-home",cx);})?;
    let mut home_album=None;
    for _ in 0..18{draw(h,cx).await?;if let Ok(key)=card(h,"arc-album-",cx){home_album=Some(key);break}scroll(h,-420.,cx)?;}
    let home_album=home_album.ok_or_else(||anyhow::anyhow!("ArchiveHome album shelf was not reachable"))?;
    shot(h,out,"home-album-shelf",cx)?;click(h,&home_album,cx)?;
    until(h,"Home album detail",cx,|v|v["section"]=="AlbumDetail").await?;
    click(h,"tb-back",cx)?;let home_back=until(h,"Back to originating Home",cx,|v|v["page"]=="local-home").await?;
    shot(h,out,"home-return",cx)?;rows.push(json!({"page":"local-home","card":home_album,"after":home_back}));
    let after_queue=rt.app().playback().snapshot().window;
    anyhow::ensure!(before_queue.as_ref().map(|w|&w.queue)==after_queue.as_ref().map(|w|&w.queue));
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"complete":true,"routes":rows,"queueUnchanged":true}))?)?;Ok(())
}
