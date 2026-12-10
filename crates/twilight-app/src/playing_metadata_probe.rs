//! Nonforeground real PlayingMusic component: selection, clipboard and metadata links.
use super::*;
use gpui::{prelude::*, *};
use std::path::Path;
use twilight_pages::playing_music::{PlayingMusicAction, PlayingMusicActions, PlayingMusicView};
type P=WindowHandle<PlayingMusicView>;

fn presented(w:&Window)->anyhow::Result<Value> {
    use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowRect, IsIconic, IsWindowVisible}};
    let hwnd=crate::capture::extract_window_hwnd(w).ok_or_else(||anyhow::anyhow!("metadata HWND missing"))?;
    let (visible,foreground,minimized)=unsafe {(IsWindowVisible(hwnd).as_bool(),GetForegroundWindow()==hwnd,IsIconic(hwnd).as_bool())};
    let mut bounds=RECT::default();unsafe {GetWindowRect(hwnd,&mut bounds)?;}
    anyhow::ensure!(visible&&!foreground&&!minimized,"metadata window must be visible, nonforeground and not minimized");
    anyhow::ensure!(bounds.right<0&&bounds.bottom<0,"metadata window moved onto the user desktop");
    Ok(json!({"visible":visible,"foreground":foreground,"minimized":minimized,"hwnd":hwnd.0 as usize,
        "bounds":[bounds.left,bounds.top,bounds.right-bounds.left,bounds.bottom-bounds.top],
        "viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]}))
}
fn selection(p:P,c:&mut AsyncApp)->anyhow::Result<Value> {
    c.update_window(p.into(),|_,w,cx| {
        let native=presented(w)?;w.refresh();w.draw(cx).clear(cx);
        let value=cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("playing-metadata-selection")
            .ok_or_else(||anyhow::anyhow!("missing metadata selection audit"))?;
        let mut value=serde_json::from_str::<Value>(value)?;
        value["window"]=native;Ok(value)
    })?
}
fn pointer(p:P,c:&mut AsyncApp,position:Point<Pixels>,kind:&str,button:MouseButton)->anyhow::Result<()> {
    c.update_window(p.into(),|_,w,cx| {
        presented(w)?;
        let event=match kind {
            "down"=>PlatformInput::MouseDown(MouseDownEvent {position,button,click_count:1,..Default::default()}),
            "up"=>PlatformInput::MouseUp(MouseUpEvent {position,button,click_count:1,..Default::default()}),
            _=>PlatformInput::MouseMove(MouseMoveEvent {position,pressed_button:(kind=="drag").then_some(button),..Default::default()}),
        };
        w.dispatch_event(event,cx);w.refresh();w.draw(cx).clear(cx);Ok::<_,anyhow::Error>(())
    })??;Ok(())
}
fn key(p:P,c:&mut AsyncApp,key:&'static str)->anyhow::Result<()> {
    c.update_window(p.into(),|_,w,cx| {
        presented(w)?;
        let key=Keystroke::parse(key)?;w.dispatch_keystroke(key.clone(),cx);
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent {keystroke:key}),cx);Ok::<_,anyhow::Error>(())
    })??;Ok(())
}
fn point_on(value:&Value,index:usize,ratio:f32)->anyhow::Result<Point<Pixels>> {
    let row=value["parts"][index]["rows"][0]["bounds"].as_array().ok_or_else(||anyhow::anyhow!("missing part {index}: {value}"))?;
    Ok(point(px(row[0].as_f64().unwrap() as f32+row[2].as_f64().unwrap() as f32*ratio),
        px(row[1].as_f64().unwrap() as f32+row[3].as_f64().unwrap() as f32/2.)))
}
fn shot(p:P,c:&mut AsyncApp,out:&Path,name:&str)->anyhow::Result<Value> {
    let selected=selection(p,c)?;
    c.update_window(p.into(),|_,w,_| {presented(w)?;w.render_to_image()?.save(out.join(format!("{name}.png"))).map_err(anyhow::Error::from)})??;
    fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&selected)?)?;
    Ok(selected)
}
fn menu_copy(p:P,c:&mut AsyncApp,position:Point<Pixels>)->anyhow::Result<()> {
    pointer(p,c,position,"down",MouseButton::Right)?;
    pointer(p,c,position,"up",MouseButton::Right)?;
    let center=c.update(|cx| {
        let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let b=audit.elements.get("pm-copy").and_then(|r|r.first()).ok_or_else(||anyhow::anyhow!("copy menu not painted"))?;
        Ok::<_,anyhow::Error>(point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.)))
    })?;
    pointer(p,c,center,"move",MouseButton::Left)?;
    pointer(p,c,center,"down",MouseButton::Left)?;
    pointer(p,c,center,"up",MouseButton::Left)
}
pub(super) async fn run(h:H,c:&mut AsyncApp,out:&Path)->anyhow::Result<()> {
    let mut model=h.update(c,|a,_,cx|a.playing_music.read(cx).model.clone())?;
    model.track_title="Title example 测试 😀".into();
    model.track_artist="Artist example 歌手 / Second artist".into();
    model.track_album="Album example 专辑".into();
    model.lines.clear();model.visualizer_open=false;model.mv_enabled=false;
    let actions=Arc::new(Mutex::new(Vec::<PlayingMusicAction>::new()));
    let log=actions.clone();
    let p=c.update(|cx| {
        let mut options=main_window_options(cx);options.show=false;options.focus=false;
        options.window_bounds=Some(WindowBounds::Windowed(Bounds::new(point(px(0.),px(0.)),size(px(1264.),px(727.)))));
        cx.open_window_sync(options,|_,cx|cx.new(|_|PlayingMusicView::new(model,PlayingMusicActions::with_handler(move |a|log.lock().unwrap().push(a.clone())))))
    })?;
    let clipboard=c.update(|cx|cx.read_from_clipboard());
    let result=async {
        c.update_window(p.into(),|_,w,_|crate::capture::present_motion_fixture(w,1264.,727.))??;
        crate::app_controller::navigation_motion_probe::resize(p,1264.,727.,c).await?;
        let mut receipts=vec![];
        shot(p,c,out,"metadata-rest")?;
        for (part,label) in [(0,"title"),(1,"artist"),(3,"album")] {
            let state=selection(p,c)?;let from=point_on(&state,part,0.05)?;let to=point_on(&state,part,0.74)?;
            pointer(p,c,from,"move",MouseButton::Left)?;pointer(p,c,from,"down",MouseButton::Left)?;
            for step in 1..=8 {pointer(p,c,from+(to-from)*(step as f32/8.),"drag",MouseButton::Left)?;}
            pointer(p,c,to,"up",MouseButton::Left)?;
            let selected=shot(p,c,out,&format!("metadata-{label}-selected"))?;
            let text=selected["selected"].as_str().unwrap_or("");
            anyhow::ensure!(text.chars().count()>2 && selected["dragged"]==true,"drag did not select {label}: {selected}");
            anyhow::ensure!(actions.lock().unwrap().is_empty(),"drag navigated on {label}");
            key(p,c,"ctrl-c")?;
            anyhow::ensure!(c.update(|cx|cx.read_from_clipboard().and_then(|v|v.text())).as_deref()==Some(text),"Ctrl+C did not copy {label} selection");
            menu_copy(p,c,to)?;
            anyhow::ensure!(c.update(|cx|cx.read_from_clipboard().and_then(|v|v.text())).as_deref()==Some(text),"menu copied whole {label} instead of selected range");
            receipts.push(json!({"part":label,"selected":text,"ctrlC":true,"menuCopy":true,"dragDidNotNavigate":true}));
        }
        let state=selection(p,c)?;let start=point_on(&state,0,0.2)?;let end=point_on(&state,3,0.7)?;
        pointer(p,c,start,"move",MouseButton::Left)?;pointer(p,c,start,"down",MouseButton::Left)?;
        pointer(p,c,end,"drag",MouseButton::Left)?;pointer(p,c,end,"up",MouseButton::Left)?;
        let cross=shot(p,c,out,"metadata-cross-lines")?;
        anyhow::ensure!(cross["selected"].as_str().is_some_and(|s|s.contains("Artist example 歌手 / Second artist")&&s.contains('\n')),"cross-field selection missing separators: {cross}");
        anyhow::ensure!(actions.lock().unwrap().is_empty(),"cross-field drag navigated");
        // A fresh click clears selection and retains ordinary metadata navigation.
        for (part,expected) in [(1,PlayingMusicAction::OpenArtist("Artist example 歌手".into())),(3,PlayingMusicAction::OpenAlbum)] {
            let state=selection(p,c)?;let at=point_on(&state,part,0.5)?;
            pointer(p,c,at,"move",MouseButton::Left)?;pointer(p,c,at,"down",MouseButton::Left)?;pointer(p,c,at,"up",MouseButton::Left)?;
            anyhow::ensure!(actions.lock().unwrap().pop()==Some(expected.clone()),"ordinary metadata click failed");
            for activation in ["enter","space"] {
                key(p,c,activation)?;
                anyhow::ensure!(actions.lock().unwrap().pop()==Some(expected.clone()),"metadata {activation} activation failed");
            }
        }
        let at=point_on(&selection(p,c)?,3,0.5)?;
        menu_copy(p,c,at)?;
        anyhow::ensure!(c.update(|cx|cx.read_from_clipboard().and_then(|v|v.text())).as_deref()==Some("Album example 专辑"),"unselected album should copy whole text");
        let native=c.update_window(p.into(),|_,w,_|presented(w))??;
        fs::write(out.join("metadata-result.json"),serde_json::to_vec_pretty(&json!({"window":native,"receipts":receipts,"crossField":cross,"ordinaryClicks":true,"keyboardLinks":true,"wholeAlbumCopy":true}))?)?;
        Ok::<_,anyhow::Error>(())
    }.await;
    if let Some(clipboard)=clipboard {c.update(|cx|cx.write_to_clipboard(clipboard));}
    c.update_window(p.into(),|_,w,_|w.remove_window())?;
    result
}
