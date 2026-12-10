//! Full key cycles over the production manual table and its nested controls.
use super::*;
use gpui::{prelude::*, *};
use twilight_pages::local_pages::{LocalPagesAction, LocalPagesActions, catalog_table::Gesture};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic, IsWindowVisible};

type Events = Arc<Mutex<Vec<LocalPagesAction>>>;
fn shown(w: &Window) -> anyhow::Result<()> {
    let hwnd = crate::capture::extract_window_hwnd(w).unwrap();
    anyhow::ensure!(w.is_visible() && unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() && GetForegroundWindow() != hwnd }, "catalog keyboard fixture is not presented safely");
    Ok(())
}
async fn draw(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..4 {
        cx.update_window(h.into(), |_, w, cx| { shown(w)?; w.refresh(); w.draw(cx).clear(cx); Ok::<_, anyhow::Error>(()) })??;
        cx.background_executor().timer(Duration::from_millis(40)).await;
    }
    Ok(())
}
fn at(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<Point<Pixels>> {
    cx.update_window(h.into(), |_, w, cx| {
        shown(w)?;
        let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|r| r.first()).ok_or_else(|| anyhow::anyhow!("missing catalog target {id}"))?;
        let p = point(px(b[0] + if id.ends_with("-title") || id.ends_with("-check") { b[2]/2. } else { 8. }), px(b[1]+b[3]/2.));
        anyhow::ensure!(p.y > px(40.) && p.y < w.viewport_size().height-px(50.), "catalog target clipped {id}: {b:?}");
        Ok(p)
    })?
}
fn pointer(h: H, p: Point<Pixels>, cancel: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        shown(w)?;
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position:p, ..Default::default() }),cx);
        w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button:MouseButton::Left, position:p, click_count:1, ..Default::default() }),cx);
        let to = if cancel { point(px(1050.),px(76.)) } else { p };
        if cancel { w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position:to, pressed_button:Some(MouseButton::Left), ..Default::default() }),cx); }
        w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button:MouseButton::Left, position:to, click_count:1, ..Default::default() }),cx);
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
fn key(h:H, name:&'static str, held:bool, release:bool, cx:&mut AsyncApp)->anyhow::Result<()> {
    cx.update_window(h.into(),|_,w,cx| {
        shown(w)?; let k=Keystroke::parse(name)?;
        if held { w.dispatch_event(PlatformInput::KeyDown(KeyDownEvent{keystroke:k.clone(),is_held:true,prefer_character_input:false}),cx); }
        else { w.dispatch_keystroke(k.clone(),cx); }
        if release { w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent{keystroke:k}),cx); }
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
fn gestures(events:&Events)->Vec<Gesture> {
    events.lock().unwrap().iter().filter_map(|a|match a {LocalPagesAction::CatalogRow{gesture,..}=>Some(*gesture),_=>None}).collect()
}
fn count(h:H,cx:&mut AsyncApp)->anyhow::Result<usize> { Ok(h.update(cx,|v,_,cx|v.local_pages.read(cx).selection.selected_count())?) }
fn shot(h:H,out:&std::path::Path,name:&str,events:&Events,cx:&mut AsyncApp)->anyhow::Result<()> {
    h.update(cx,|v,w,cx| {
        shown(w)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        let page=v.local_pages.read(cx);
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({"visible":true,"foreground":false,"selection":page.selection.selected_ranges,"actions":format!("{:?}",*events.lock().unwrap()),"dialog":format!("{:?}",v.dialogs_host.read(cx).model.active_dialog)}))?)?;
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
pub(super) async fn run(h:H,out:&std::path::Path,rt:&Arc<TwilightRuntime>,cx:&mut AsyncApp)->anyhow::Result<()> {
    h.update(cx,|_,w,_|crate::capture::present_motion_fixture(w,1264.,727.))??;
    super::super::navigation_motion_probe::resize(h,1264.,727.,cx).await?;
    for _ in 0..40 {
        draw(h,cx).await?;
        if h.update(cx,|v,_,cx|v.local_pages.read(cx).library_rows.as_ref().is_some_and(|r|r.total==408))? {break;}
    }
    if h.update(cx,|v,_,cx|v.shell.read(cx).model.menu_open)? {super::super::drawer_motion_probe::click(h,"tb-menu",cx)?;draw(h,cx).await?;}
    let log=Arc::new(Mutex::new(Vec::new()));
    let record=log.clone();
    h.update(cx,|v,_,cx|v.local_pages.update(cx,|page,cx| {
        let forward=page.actions.clone();
        page.actions=LocalPagesActions::with_handler(move |a| {record.lock().unwrap().push(a.clone());forward.dispatch(a);});
        cx.notify();
    }))?;
    draw(h,cx).await?;
    let before=rt.app().playback().snapshot();
    shot(h,out,"rest",&log,cx)?;
    pointer(h,at(h,"sl-row-0",cx)?,false,cx)?;draw(h,cx).await?;
    log.lock().unwrap().clear();
    key(h,"space",false,true,cx)?;draw(h,cx).await?;
    anyhow::ensure!(count(h,cx)?==1 && gestures(&log)==[Gesture::Toggle],"manual row Space dispatched {:?}, selected {}",gestures(&log),count(h,cx)?);
    shot(h,out,"row-space-selected",&log,cx)?;
    log.lock().unwrap().clear();key(h,"space",true,true,cx)?;draw(h,cx).await?;
    anyhow::ensure!(count(h,cx)?==1 && gestures(&log).is_empty(),"held Space toggled or clicked the manual row");
    key(h,"space",false,true,cx)?;draw(h,cx).await?;
    anyhow::ensure!(count(h,cx)?==0 && gestures(&log)==[Gesture::Toggle]);
    log.lock().unwrap().clear();key(h,"ctrl-space",false,true,cx)?;draw(h,cx).await?;
    anyhow::ensure!(count(h,cx)?==1 && gestures(&log)==[Gesture::Toggle]);
    log.lock().unwrap().clear();key(h,"shift-space",false,true,cx)?;draw(h,cx).await?;
    anyhow::ensure!(count(h,cx)?==1 && gestures(&log).is_empty());
    // A nested native checkbox changes one selection on a complete key cycle.
    pointer(h,at(h,"sl-row-1-check",cx)?,false,cx)?;draw(h,cx).await?;
    anyhow::ensure!(count(h,cx)?==2);
    log.lock().unwrap().clear();key(h,"space",false,true,cx)?;draw(h,cx).await?;
    anyhow::ensure!(count(h,cx)?==1 && gestures(&log)==[Gesture::Toggle] && h.update(cx,|v,_,cx|v.local_pages.read(cx).selection.is_selected(0) && !v.local_pages.read(cx).selection.is_selected(1))?,"checkbox Space dispatched {:?}",*log.lock().unwrap());
    shot(h,out,"checkbox-space",&log,cx)?;
    log.lock().unwrap().clear();key(h,"enter",false,true,cx)?;draw(h,cx).await?;
    anyhow::ensure!(count(h,cx)?==1 && gestures(&log).is_empty(),"checkbox Enter dispatched {:?}",gestures(&log));
    log.lock().unwrap().clear();key(h,"enter",true,true,cx)?;draw(h,cx).await?;
    anyhow::ensure!(count(h,cx)?==1 && gestures(&log).is_empty());
    // Pointer cancellation leaves the title focused without opening metadata.
    pointer(h,at(h,"sl-row-0-title",cx)?,true,cx)?;draw(h,cx).await?;
    anyhow::ensure!(gestures(&log).is_empty() && h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.active_dialog.is_none())?,"cancelled title press executed an action");
    key(h,"enter",false,true,cx)?;draw(h,cx).await?;
    anyhow::ensure!(gestures(&log)==[Gesture::Info],"title Enter dispatched {:?}",gestures(&log));
    anyhow::ensure!(h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::TrackInfo))?);
    shot(h,out,"title-keyboard-info",&log,cx)?;
    let after=rt.app().playback().snapshot();
    anyhow::ensure!(before.window.as_ref().map(|w|&w.queue)==after.window.as_ref().map(|w|&w.queue) && before.clock.state==after.clock.state,"table keys altered playback");
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"completed":true,"visible":true,"foreground":false,"manualSpace":true,"ctrlSpace":true,"shiftSpaceIgnored":true,"heldSpaceIgnored":true,"checkboxSpaceOnce":true,"checkboxEnterIgnored":true,"heldEnterIgnored":true,"cancelledTitleDidNotOpen":true,"titleEnterOnce":true,"queuePreserved":true}))?)?;
    Ok(())
}
