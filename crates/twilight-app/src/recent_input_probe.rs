//! Complete input cycles on the real recent-history page, without an audio engine.
use super::*;
#[path="recent_motion_probe.rs"] mod motion;
use gpui::{prelude::*, *};
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic, IsWindowVisible};

fn presented(w: &Window) -> anyhow::Result<()> {
    let hwnd = crate::capture::extract_window_hwnd(w).ok_or_else(|| anyhow::anyhow!("recent HWND missing"))?;
    anyhow::ensure!(w.is_visible() && unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() && GetForegroundWindow() != hwnd }, "recent window not safely presented");
    Ok(())
}
async fn render(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..3 {
        cx.update_window(h.into(), |_, w, cx| {
            presented(w)?;cx.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.clear();w.refresh();w.draw(cx).clear(cx);Ok::<_,anyhow::Error>(())
        })??;
        cx.background_executor().timer(Duration::from_millis(45)).await;
    }
    Ok(())
}
fn point_for(h:H,id:&str,is_row:bool,cx:&mut AsyncApp)->anyhow::Result<Point<Pixels>> {
    cx.update_window(h.into(),|_,w,cx|{
        presented(w)?;
        let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|v|v.first()).ok_or_else(||anyhow::anyhow!("missing {id}"))?;
        let p=point(px(b[0]+if is_row{5.}else{b[2]/2.}),px(b[1]+b[3]/2.));
        anyhow::ensure!(p.y>px(40.)&&p.y<w.viewport_size().height-px(55.),"clipped {id}: {b:?}");Ok(p)
    })?
}
fn press(h:H,p:Point<Pixels>,modifiers:Modifiers,cancel:bool,cx:&mut AsyncApp)->anyhow::Result<()> {
    cx.update_window(h.into(),|_,w,cx|{
        presented(w)?;
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:p,..Default::default()}),cx);
        w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position:p,button:MouseButton::Left,click_count:1,modifiers,..Default::default()}),cx);
        let dest=if cancel{point(px(45.),px(48.))}else{p};
        if cancel{w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:dest,pressed_button:Some(MouseButton::Left),modifiers,..Default::default()}),cx);}
        w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position:dest,button:MouseButton::Left,click_count:1,modifiers,..Default::default()}),cx);
        Ok::<_,anyhow::Error>(())
    })??;Ok(())
}
fn stroke(h:H,name:&'static str,repeat:bool,cx:&mut AsyncApp)->anyhow::Result<()> {
    cx.update_window(h.into(),|_,w,cx|{
        presented(w)?;let k=Keystroke::parse(name)?;
        if repeat{w.dispatch_event(PlatformInput::KeyDown(KeyDownEvent{keystroke:k.clone(),is_held:true,prefer_character_input:false}),cx);}
        else{w.dispatch_keystroke(k.clone(),cx);}
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent{keystroke:k}),cx);Ok::<_,anyhow::Error>(())
    })??;Ok(())
}
async fn expect_count(h:H,n:u64,cx:&mut AsyncApp)->anyhow::Result<()> {
    render(h,cx).await?;let s=state(h,cx)?;anyhow::ensure!(s["selectedCount"]==n,"expected {n} selected: {s}");Ok(())
}
fn capture(h:H,out:&Path,label:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    h.update(cx,|a,w,cx|{
        presented(w)?;w.render_to_image()?.save(out.join(format!("{label}.png")))?;
        fs::write(out.join(format!("{label}.json")),serde_json::to_vec_pretty(&json!({"visible":true,"foreground":false,"library":a.provider_library.read(cx).observed(),"dialog":format!("{:?}",a.dialogs_host.read(cx).model.active_dialog)}))?)?;Ok::<_,anyhow::Error>(())
    })??;Ok(())
}
pub fn run(out:PathBuf)->anyhow::Result<()> {run_mode(out,false)}
async fn take_action(h:H,id:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    press(h,point_for(h,id,false,cx)?,Modifiers::default(),false,cx)?;render(h,cx).await
}
async fn history_scroll(h:H,dy:f32,cx:&mut AsyncApp)->anyhow::Result<()> {
    cx.update_window(h.into(),|_,w,cx|{
        presented(w)?;
        w.dispatch_event(PlatformInput::Scroll(ScrollEvent {position:point(px(800.),px(550.)),delta:ScrollDelta::Pixels(point(px(0.),px(dy))),..Default::default()}),cx);
        Ok::<_,anyhow::Error>(())
    })??;render(h,cx).await
}
async fn observe(h:H,cx:&mut AsyncApp,name:&str,test:impl Fn(&TwilightDesktopApp,&App)->bool)->anyhow::Result<()> {
    for _ in 0..48 {
        render(h,cx).await?;
        if h.update(cx,|app,_,cx|test(app,cx))? {return Ok(())}
    }
    anyhow::bail!("{name} did not settle: {}",state(h,cx)?)
}
async fn selection_flow(h:H,rt:&TwilightRuntime,out:&Path,cx:&mut AsyncApp)->anyhow::Result<()> {
    use super::super::library_removal::{Mode,Surface};
    use twilight_db::{library::get_track_by_id,personal};
    let initial=rt.app().playback().snapshot().window.unwrap();
    let receipt=Arc::new(Mutex::new(Vec::new()));let for_mock=receipt.clone();
    h.update(cx,|a,_,_|a.removal.recycle=Some(Arc::new(move|p|{
        for_mock.lock().unwrap().push(p.to_owned());Err("test recycler must only be reached by confirmation".into())
    })))?;
    let file=get_track_by_id(rt.app().db(),"recent-0")?.unwrap().portable_path;
    press(h,point_for(h,"stream-row-0",true,cx)?,Modifiers{control:true,..Default::default()},false,cx)?;expect_count(h,1,cx).await?;
    take_action(h,"recent-check-2",cx).await?;expect_count(h,2,cx).await?;
    stroke(h,"enter",false,cx)?;expect_count(h,2,cx).await?;
    stroke(h,"space",false,cx)?;expect_count(h,1,cx).await?;
    stroke(h,"space",true,cx)?;expect_count(h,1,cx).await?;
    stroke(h,"space",false,cx)?;expect_count(h,2,cx).await?;
    take_action(h,"recent-check-3",cx).await?;expect_count(h,3,cx).await?;
    capture(h,out,"range-selected",cx)?;
    take_action(h,"recent-selection-tags",cx).await?;
    observe(h,cx,"tag manager",|a,cx|a.dialogs_host.read(cx).model.file_tags.as_ref().is_some_and(|m|!m.busy&&m.selection_ready&&m.error.is_empty()&&m.local_tracks==2&&m.files.iter().map(|f|f.id.as_str()).eq(["recent-0","recent-2"]))).await?;
    capture(h,out,"local-tag-manager",cx)?;
    take_action(h,"file-tags-close",cx).await?;
    take_action(h,"recent-selection-loudness",cx).await?;
    observe(h,cx,"loudness",|a,cx|{let m=&a.dialogs_host.read(cx).model;m.active_dialog==Some(DialogKind::LibraryLoudness)&&m.maintenance.loudness_total==2}).await?;
    capture(h,out,"local-loudness",cx)?;stroke(h,"escape",false,cx)?;render(h,cx).await?;
    for (id,mode) in [("recent-selection-remove",Mode::Library),("recent-selection-trash",Mode::Trash)] {
        take_action(h,id,cx).await?;
        observe(h,cx,"confirm local files",|a,_|matches!(&a.removal.surface,Some(Surface::Confirm{mode:m,files:2}) if *m==mode)).await?;
        capture(h,out,if mode==Mode::Trash{"confirm-trash"}else{"confirm-library"},cx)?;
        take_action(h,"removal-cancel",cx).await?;
        anyhow::ensure!(get_track_by_id(rt.app().db(),"recent-0")?.is_some()&&Path::new(&file).is_file()&&receipt.lock().unwrap().is_empty());
    }
    let favorites=||->anyhow::Result<Vec<String>>{
        let Some(p)=personal::list_playlists(rt.app().db())?.into_iter().find(|p|p.is_favorites_backing)else{return Ok(vec![])};
        Ok(personal::get_playlist_items(rt.app().db(),&p.id)?.into_iter().map(|r|r.track_id).collect())
    };
    for n in [3,0]{
        take_action(h,"recent-selection-favorite",cx).await?;
        for _ in 0..40{render(h,cx).await?;if favorites()?.len()==n{break}}
        anyhow::ensure!(favorites()?.len()==n,"favorite count did not become {n}: {:?}",favorites()?);
        expect_count(h,3,cx).await?;
        let expected=if n==3{"已加入应用收藏 3 首"}else{"已移出应用收藏 3 首"};
        observe(h,cx,"inline favorite status",|a,cx|a.provider_library.read(cx).observed()["actions"]["recentStatus"]==expected).await?;
        anyhow::ensure!(state(h,cx)?["actions"]["notice"].is_null(),"bulk favorite emitted a floating notice");
    }
    take_action(h,"recent-selection-all",cx).await?;expect_count(h,405,cx).await?;
    history_scroll(h,-1500.,cx).await?;
    anyhow::ensure!(state(h,cx)?["scroll"]["first"].as_u64().unwrap_or(0)>0,"toolbar scroll did not leave history header");
    anyhow::ensure!(point_for(h,"recent-selection-append",false,cx).is_err(),"recent toolbar remained visible below the history header");
    capture(h,out,"selected-scrolled",cx)?;
    history_scroll(h,20000.,cx).await?;
    expect_count(h,405,cx).await?;
    take_action(h,"recent-selection-append",cx).await?;
    observe(h,cx,"tail append finished",|a,cx|a.provider_library.read(cx).observed()["selectedCount"]==0).await?;
    let appended=rt.app().playback().snapshot().window.unwrap();
    anyhow::ensure!(appended.queue.id==initial.queue.id&&appended.queue.total==406&&appended.current.as_ref().unwrap().entry_id==initial.current.as_ref().unwrap().entry_id);
    let tail=twilight_db::queue::read_queue_page(rt.app().db(),&appended.queue.id,402,4)?.items;
    anyhow::ensure!(tail.iter().map(|r|r.track_id.as_str()).eq(["recent-401","recent-402","recent-403","recent-404"]));
    history_scroll(h,20000.,cx).await?;
    anyhow::ensure!(state(h,cx)?["actions"]["recentStatus"]=="已添加 405 首到播放队列" && state(h,cx)?["actions"]["notice"].is_null(),"append status not inline");
    capture(h,out,"appended-inline",cx)?;
    press(h,point_for(h,"stream-row-0",true,cx)?,Modifiers{control:true,..Default::default()},false,cx)?;expect_count(h,1,cx).await?;
    take_action(h,"recent-selection-clear",cx).await?;expect_count(h,0,cx).await?;
    press(h,point_for(h,"stream-row-0",true,cx)?,Modifiers{control:true,..Default::default()},false,cx)?;expect_count(h,1,cx).await?;
    take_action(h,"recent-selection-remove",cx).await?;
    observe(h,cx,"final library confirmation",|a,_|matches!(a.removal.surface,Some(Surface::Confirm{files:1,..}))).await?;
    take_action(h,"removal-accept",cx).await?;
    observe(h,cx,"one local record removed",|a,_|!a.removal.busy&&a.removal.surface.is_none()).await?;
    anyhow::ensure!(get_track_by_id(rt.app().db(),"recent-0")?.is_none()&&Path::new(&file).is_file()&&receipt.lock().unwrap().is_empty());
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"complete":true,"selected":[0,2,3],"all":405,"toolbarScrolledAway":true,"returnedToAppend":true,"appendTailTotal":406,"currentPreserved":true,"localFiles":2,"favoriteToggle":[3,0],"tagManager":true,"loudness":true,"libraryAndTrashCancelPreservedFiles":true,"libraryConfirmKeptDiskFile":true,"recyclerCalls":0}))?)?;
    Ok(())
}
pub fn run_selection(out:PathBuf)->anyhow::Result<()> {run_mode(out,true)}
fn run_mode(out:PathBuf,selection:bool)->anyhow::Result<()> {
    fs::create_dir_all(&out)?;let profile=tempfile::tempdir_in(&out)?;
    unsafe{std::env::set_var("TWILIGHT_GPUI_PROFILE",profile.path());}
    let io=tokio::runtime::Runtime::new()?;
    let mut cfg=twilight_core::TwilightRuntimeConfig::isolated(profile.path(),None);
    cfg.auto_activate_bundled_providers=false;cfg.bundled_plugins_dir=Some(profile.path().join("absent"));
    let rt=TwilightRuntime::new(cfg)?;io.block_on(rt.choose_metadata_setup(false))?;
    seed(rt.app().db(),profile.path())?;
    let recent_motion=std::env::var_os("TWILIGHT_GPUI_RECENT_MOTION").is_some();
    if selection || recent_motion {
        // Queue mutations use the production transport fence, which needs a live
        // engine even while paused. Configure Bridge before attaching it.
        let cfg=twilight_core::tae::OutputConfig{output:twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),device_id:"48000/2".into(),..Default::default()};
        rt.app().update_settings(|s|{s.audio_output=cfg.output.clone();s.audio_device=cfg.device_id.clone();s.audio_processing.direct_mode=false;s.software_volume=0.;})?;
        let engine=Arc::new(twilight_core::tae::Engine::new()?);
        engine.set_output_backend(&cfg.output)?;engine.set_output_device(&cfg.device_id)?;engine.set_output_config(&cfg)?;
        rt.app().attach_native_engine(engine)?;rt.app().playback().apply_output_config(cfg)?;
        rt.app().playback().tick(now_epoch_ms())?;super::checked_bridge(&rt)?;
        rt.app().playback().load_tracks(&[twilight_db::queue::QueueInsertItem{track_id:"recent-4".into(),snapshot_json:None}],0,twilight_core::PlaybackOrderMode::ListLoop,"recent-selection",false)?;
    }
    let dark=recent_motion && std::env::var_os("TWILIGHT_GPUI_RECENT_DARK").is_some();
    rt.app().update_settings(|s|{s.onboarding_completed=true;s.theme=if dark {ThemeMode::Dark}else{ThemeMode::Light};s.smtc_enabled=false;s.watch_library=false;s.online_lyrics_fallback=false;s.track_activation_mode=twilight_core::TrackActivationMode::DoubleClick;})?;
    let done=Arc::new(Mutex::new(None));let result=done.clone();let shutdown=rt.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_quit_mode(QuitMode::Explicit);
        let mut audit=twilight_ui::audit::NativeUiAudit::default();if recent_motion{audit.values.insert("control-transition-clock-ms".into(),"0".into());}cx.set_global(audit);SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move|cx|{
            let job=async{
                let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;
                    cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut a=TwilightDesktopApp::new(None,w,cx);a.navigate_to_page("recent",cx);a}))})?;
                ready(h,405,cx).await?;
                h.update(cx,|_,w,_|crate::capture::present_motion_fixture(w,1264.,850.))??;
                super::super::navigation_motion_probe::resize(h,1264.,850.,cx).await?;
                render(h,cx).await?;
                if h.update(cx,|v,_,cx|v.shell.read(cx).model.menu_open)?{
                    press(h,point_for(h,"tb-menu",false,cx)?,Modifiers::default(),false,cx)?;
                    cx.background_executor().timer(Duration::from_millis(350)).await;render(h,cx).await?;
                }
                if recent_motion{return Box::pin(motion::run(h,&rt,&out,cx)).await;}
                let before=rt.app().playback().snapshot();
                if selection{let result=Box::pin(selection_flow(h,&rt,&out,cx)).await;if result.is_err(){let _=capture(h,&out,"failed-selection",cx);}return result;}
                capture(h,&out,"initial",cx)?;
                let row0=point_for(h,"stream-row-0",true,cx)?;
                press(h,row0,Modifiers::default(),false,cx)?;expect_count(h,0,cx).await?;
                for (k,repeat,n) in [("space",false,1),("space",true,1),("shift-space",false,1),("alt-space",false,1),("enter",true,1),("ctrl-space",false,0)]{
                    stroke(h,k,repeat,cx)?;expect_count(h,n,cx).await?;
                }
                press(h,point_for(h,"stream-row-0",true,cx)?,Modifiers{control:true,..Default::default()},false,cx)?;expect_count(h,1,cx).await?;
                press(h,point_for(h,"stream-row-2",true,cx)?,Modifiers::default(),false,cx)?;expect_count(h,2,cx).await?;
                press(h,point_for(h,"stream-row-3",true,cx)?,Modifiers{shift:true,..Default::default()},false,cx)?;expect_count(h,3,cx).await?;
                capture(h,&out,"range-selected",cx)?;
                stroke(h,"ctrl-a",false,cx)?;expect_count(h,405,cx).await?;
                stroke(h,"escape",false,cx)?;expect_count(h,0,cx).await?;
                press(h,point_for(h,"stream-row-title-0",false,cx)?,Modifiers::default(),true,cx)?;render(h,cx).await?;
                anyhow::ensure!(h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.active_dialog.is_none())?);
                stroke(h,"enter",false,cx)?;render(h,cx).await?;
                anyhow::ensure!(h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::TrackInfo))?,"title keyboard did not open information");
                capture(h,&out,"title-info",cx)?;
                let after=rt.app().playback().snapshot();
                anyhow::ensure!(before.window.as_ref().map(|w|&w.queue)==after.window.as_ref().map(|w|&w.queue) && before.clock.state==after.clock.state,"selection changed queue");
                fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"complete":true,"visible":true,"foreground":false,"rowRetainsFocus":true,"fullKeyCycles":true,"heldAndModifiedKeysIgnored":true,"shiftAddsExistingRange":true,"selectAll":405,"titleReleaseCancel":true,"titleEnter":true,"queuePreserved":true}))?)?;
                Ok::<_,anyhow::Error>(())
            }.await;
            if let Err(e)=&job{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));}
            *done.lock().unwrap()=Some(job);cx.update(|cx|cx.quit());
        }).detach();
    });
    io.block_on(shutdown.shutdown_async())?;result.lock().unwrap().take().ok_or_else(||anyhow::anyhow!("recent input fixture did not finish"))?
}
