//! Real playback clock and PlayingMusic input in a visible nonforeground fixture.
use super::*;
use gpui::{prelude::*, *};
use std::path::Path;
use twilight_pages::playing_music::{LyricLineModel, LyricsFocusLineCount, PlayingMusicAction, PlayingMusicActions, PlayingMusicView};

#[path="playing_cinema_probe.rs"] mod cinema_probe;
type P=WindowHandle<BrowseFixture>;
struct BrowseFixture {
    page:Entity<PlayingMusicView>,
    host:Entity<TwilightDesktopApp>,
}
impl Render for BrowseFixture {
    fn render(&mut self,_:&mut Window,cx:&mut Context<Self>)->impl IntoElement {
        div().size_full().when(std::env::var_os("TWILIGHT_GPUI_MV_DOCK_FRAME").is_some(),|d|d.bg(rgb(0x27313b)).font(gpui::Font{family:cx.global::<twilight_ui::ActiveThemeState>().palette.font_family.clone(),fallbacks:Some(gpui::FontFallbacks::from_fonts(vec!["MiSans".into(),"Microsoft YaHei UI".into()])),..Default::default()})).child(self.page.clone()).on_key_down(cx.listener(|v,e:&KeyDownEvent,w,cx|{
            // Production owns unhandled Tab at the desktop root. This standalone
            // page uses that same handler, preserving its real focus traversal.
            if e.keystroke.key=="tab" {v.host.update(cx,|app,cx|app.handle_key_down(e,w,cx));}
        }))
    }
}
#[derive(Default)]
struct PcmProgress { frames:u64, packets:u64, error:Option<String> }
struct BridgePump {
    stop:Arc<std::sync::atomic::AtomicBool>,
    progress:Arc<Mutex<PcmProgress>>,
    worker:Option<std::thread::JoinHandle<()>>,
}
impl BridgePump {
    fn start(engine:Arc<twilight_core::tae::Engine>)->anyhow::Result<Self> {
        let stop=Arc::new(std::sync::atomic::AtomicBool::new(false));
        let progress=Arc::new(Mutex::new(PcmProgress::default()));
        let shutdown=stop.clone();let stats=progress.clone();
        let worker=std::thread::Builder::new().name("lyric-probe-pcm".into()).spawn(move||{
            let start=std::time::Instant::now();let mut consumed=0u64;
            while !shutdown.load(std::sync::atomic::Ordering::Acquire) {
                // Bridge has no timer/device callback. Consume the actual decoded
                // PCM at its negotiated sample rate, as a receiver normally does.
                let due=(start.elapsed().as_secs_f64()*48000.) as u64;
                let frames=due.saturating_sub(consumed).min(2048) as usize;
                if frames>0 {
                    let result=(||->anyhow::Result<u64>{
                        let packet=engine.pull_bridge_pcm_timeline(frames,2,16384)?
                            .ok_or_else(||anyhow::anyhow!("Bridge PCM stream unavailable"))?;
                        anyhow::ensure!(packet.pcm_info.sample_rate==48000&&packet.pcm_info.channels==2,"Bridge PCM format changed");
                        let count=u64::from(packet.pcm_info.frames);
                        let mut stats=stats.lock().unwrap();stats.frames+=count;stats.packets+=u64::from(count>0);Ok(count)
                    })();
                    match result {Ok(count)=>consumed+=count,Err(error)=>{stats.lock().unwrap().error=Some(error.to_string());break;}}
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        })?;
        Ok(Self{stop,progress,worker:Some(worker)})
    }
    fn receipt(&self)->anyhow::Result<Value> {
        let state=self.progress.lock().unwrap();
        anyhow::ensure!(state.error.is_none(),"PCM consumer failed: {:?}",state.error);
        Ok(json!({"frames":state.frames,"packets":state.packets,"sampleRate":48000,"channels":2}))
    }
}
impl Drop for BridgePump {
    fn drop(&mut self) {
        self.stop.store(true,std::sync::atomic::Ordering::Release);
        if let Some(worker)=self.worker.take(){let _=worker.join();}
    }
}
fn safe_window(w:&Window)->anyhow::Result<Value> {
    use windows::Win32::{Foundation::RECT,UI::WindowsAndMessaging::*};
    let hwnd=crate::capture::extract_window_hwnd(w).ok_or_else(||anyhow::anyhow!("missing lyric HWND"))?;
    let mut rect=RECT::default();unsafe {GetWindowRect(hwnd,&mut rect)?;}
    let (visible,foreground,minimized)=unsafe {(IsWindowVisible(hwnd).as_bool(),GetForegroundWindow()==hwnd,IsIconic(hwnd).as_bool())};
    anyhow::ensure!(visible&&!foreground&&!minimized&&rect.right<0&&rect.bottom<0,"lyric probe left its visible nonforeground offscreen window");
    Ok(json!({"visible":visible,"foreground":foreground,"bounds":[rect.left,rect.top,rect.right-rect.left,rect.bottom-rect.top]}))
}
fn draw(p:P,c:&mut AsyncApp)->anyhow::Result<Value> {
    c.update_window(p.into(),|_,w,cx|{safe_window(w)?;w.refresh();w.draw(cx).clear(cx);Ok::<_,anyhow::Error>(())})??;
    Ok(p.update(c,|v,_,cx|v.page.read(cx).lyric_viewport_observation())?)
}
fn shot(p:P,c:&mut AsyncApp,out:&Path,name:&str)->anyhow::Result<Value> {
    let mut state=draw(p,c)?;
    state["window"]=c.update_window(p.into(),|_,w,cx|{
        let mut native=safe_window(w)?;native["focus"]=json!(format!("{:?}",w.focused(cx)));
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_,anyhow::Error>(native)
    })??;
    fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&state)?)?;Ok(state)
}
fn pointer(p:P,c:&mut AsyncApp,position:Point<Pixels>,kind:&str,button:MouseButton)->anyhow::Result<()> {
    c.update_window(p.into(),|_,w,cx|{
        safe_window(w)?;
        let event=match kind {
            "down"=>PlatformInput::MouseDown(MouseDownEvent{position,button,click_count:1,..Default::default()}),
            "up"=>PlatformInput::MouseUp(MouseUpEvent{position,button,click_count:1,..Default::default()}),
            _=>PlatformInput::MouseMove(MouseMoveEvent{position,pressed_button:(kind=="drag").then_some(button),..Default::default()}),
        };w.dispatch_event(event,cx);Ok::<_,anyhow::Error>(())
    })??;draw(p,c)?;Ok(())
}
fn key(p:P,c:&mut AsyncApp,key:&'static str)->anyhow::Result<()> {
    c.update_window(p.into(),|_,w,cx|{
        safe_window(w)?;let stroke=Keystroke::parse(key)?;w.dispatch_keystroke(stroke.clone(),cx);
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent{keystroke:stroke}),cx);Ok::<_,anyhow::Error>(())
    })??;draw(p,c)?;Ok(())
}
fn center(c:&mut AsyncApp,id:&str)->anyhow::Result<Point<Pixels>> {
    c.update(|cx| {
        let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|b|b.first())
            .ok_or_else(||anyhow::anyhow!("missing {id}"))?;
        Ok(point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.)))
    })
}
fn wheel(p:P,c:&mut AsyncApp,delta:f32)->anyhow::Result<()> {
    c.update_window(p.into(),|_,w,cx|{
        safe_window(w)?;
        w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position:point(px(950.),px(330.)),delta:ScrollDelta::Pixels(point(px(0.),px(delta))),..Default::default()}),cx);
        Ok::<_,anyhow::Error>(())
    })??;draw(p,c)?;Ok(())
}
fn sync_clock(p:P,rt:&TwilightRuntime,c:&mut AsyncApp)->anyhow::Result<Value> {
    let native=rt.app().playback().native().unwrap();
    anyhow::ensure!(native.router.committed_config().output.as_str()=="bridge-pcm","unexpected playback output");
    let clock=rt.app().playback().tick(crate::app_controller::now_epoch_ms())?.clock;
    p.update(c,|v,_,cx|v.page.update(cx,|v,cx|{let mut model=v.model.clone();model.position_sec=clock.position;model.is_playing=clock.state==PlaybackTransportState::Playing;v.update_model(model,false);cx.notify();}))?;
    draw(p,c)
}
async fn wait(p:P,rt:&TwilightRuntime,c:&mut AsyncApp,ms:u64)->anyhow::Result<Value> {
    let deadline=std::time::Instant::now()+Duration::from_millis(ms);
    loop {let state=sync_clock(p,rt,c)?;if std::time::Instant::now()>=deadline{return Ok(state)}c.background_executor().timer(Duration::from_millis(20)).await;}
}
fn rows(state:&Value,field:&str)->Vec<f64> {state["rows"].as_array().unwrap().iter().map(|r|r[field].as_f64().unwrap()).collect()}
pub(super) async fn run(h:H,rt:&TwilightRuntime,c:&mut AsyncApp,out:&Path)->anyhow::Result<()> {
    let (mut model, material_loader)=h.update(c,|v,_,cx|{
        let page=v.playing_music.read(cx);
        (page.model.clone(),page.stage.material_loader.clone())
    })?;
    let material_loader=material_loader.ok_or_else(||anyhow::anyhow!("production player has no static background renderer"))?;
    model.track_title="Lyrics browse / continuous playback".into();model.track_artist="Twilight Echo".into();model.track_album="Fixture".into();
    model.lines=(0..16).map(|i|LyricLineModel{row_key:format!("browse-{i}"),start_sec:Some(i as f64*2.),end_sec:Some(i as f64*2.+1.8),timed:true,text:format!("Line {i:02} · 歌词浏览继续播放"),translation:None,romanization:None,words:vec![],voices:vec![]}).collect();
    model.position_sec=4.2;model.is_playing=false;model.visualizer_open=false;model.mv_enabled=false;
    model.appearance.focus_line_count=LyricsFocusLineCount::One;
    let actions=Arc::new(Mutex::new(Vec::<PlayingMusicAction>::new()));let log=actions.clone();
    let host=h.update(c,|_,_,cx|cx.entity())?;
    let p=c.update(|cx|{let mut options=main_window_options(cx);options.show=false;options.focus=false;
        cx.open_window_sync(options,|_,cx|cx.new(|cx|BrowseFixture{
            page:cx.new(|_|{
                let mut page=PlayingMusicView::new(model,PlayingMusicActions::with_handler(move|a|log.lock().unwrap().push(a.clone())));
                page.stage.backdrop=twilight_core::NowPlayingBackground::Solid;
                page.stage.material_loader=Some(material_loader);
                page
            }),host,
        }))})?;
    let result=async {
        c.update_window(p.into(),|_,w,_|crate::capture::present_motion_fixture(w,1264.,727.))??;
        crate::app_controller::navigation_motion_probe::resize(p,1264.,727.,c).await?;
        if std::env::var_os("TWILIGHT_GPUI_PLAYING_CINEMA_COMPARE").is_some() {
            return cinema_probe::run(p,c,out,&actions).await;
        }
        if std::env::var_os("TWILIGHT_GPUI_PLAYING_STATIC_COMPARE").is_some() {
            for (tone,mode) in [("pureWhite",ThemeMode::Light),("dark",ThemeMode::Dark)] {
                super::tone(h,tone,c).await?;
                p.update(c,|v,_,cx|v.page.update(cx,|page,cx|{page.model.theme_mode=mode;cx.notify();}))?;
                for _ in 0..80 {
                    draw(p,c)?;
                    if p.update(c,|v,_,cx|v.page.read(cx).stage.is_static_material_ready())? {break;}
                    c.background_executor().timer(Duration::from_millis(25)).await;
                }
                anyhow::ensure!(p.update(c,|v,_,cx|v.page.read(cx).stage.is_static_material_ready())?,"{tone} static player material not ready");
                shot(p,c,out,&format!("{tone}-solid"))?;
            }
            // Check the actual desktop player as well as the like-for-like lyric fixture.
            super::tone(h,"pureWhite",c).await?;
            rt.app().update_settings(|s|s.now_playing_background=twilight_core::NowPlayingBackground::Solid)?;
            h.update(c,|v,_,cx|{v.hydrate_appearance_from_runtime(cx);v.sync_shell_chrome(cx);cx.notify();})?;
            for _ in 0..60 {
                super::frame(h,c).await?;
                if h.update(c,|v,_,cx|{let p=v.playing_music.read(cx);p.stage.backdrop==twilight_core::NowPlayingBackground::Solid && p.stage.is_static_material_ready()})?{break;}
            }
            anyhow::ensure!(h.update(c,|v,_,cx|{let p=v.playing_music.read(cx);p.stage.backdrop==twilight_core::NowPlayingBackground::Solid && p.stage.is_static_material_ready()})?,"desktop player did not apply the stored solid background");
            super::capture(h,out,"desktop-solid",c)?;
            return Ok(());
        }
        rt.app().playback().seek(4.2)?;rt.app().playback().set_volume(0.)?;rt.app().playback().play()?;
        let pump=BridgePump::start(rt.app().playback().native().unwrap().engine.clone())?;
        wait(p,rt,c,250).await?;let focus=shot(p,c,out,"browse-focus-rest")?;
        anyhow::ensure!(rows(&focus,"opacity").iter().filter(|v|**v>0.01).count()==1,"focus fixture must start with one visible row");
        wait(p,rt,c,120).await?;wheel(p,c,-110.)?;
        let started=shot(p,c,out,"browse-start")?;
        let initial_pcm=pump.receipt()?;
        anyhow::ensure!(started["browsing"]==true&&rows(&started,"opacity").iter().all(|v|*v>0.01),"manual browse did not expand focus");
        let targets=rows(&started,"target");
        anyhow::ensure!(rows(&started,"top").iter().zip(&targets).any(|(a,b)|(a-b).abs()>1.),"wheel snapped rather than animating");
        wait(p,rt,c,2200).await?;let crossed=shot(p,c,out,"browse-clock-crossed")?;
        let crossed_pcm=pump.receipt()?;
        fs::write(out.join("browse-clock-evidence.json"),serde_json::to_vec_pretty(&json!({"initialPcm":initial_pcm,"crossedPcm":crossed_pcm,
            "engine":serde_json::from_str::<Value>(&rt.app().playback().native().unwrap().engine.playback_info_json()?)?,
            "coreClock":rt.app().playback().snapshot().clock,"initial":started["position"],"crossed":crossed["position"]}))?)?;
        anyhow::ensure!(crossed_pcm["frames"].as_u64().unwrap()>initial_pcm["frames"].as_u64().unwrap()+48000,"decoder did not deliver one second of PCM while browsing");
        anyhow::ensure!(crossed["position"].as_f64().unwrap()>started["position"].as_f64().unwrap()+1.,"real playback clock did not advance");
        anyhow::ensure!(crossed["anchor"]!=started["anchor"]&&crossed["browsing"]==true,"fixture did not cross a lyric while browsing");
        anyhow::ensure!(rows(&crossed,"target")==targets,"automatic follow moved a manually browsed viewport");
        anyhow::ensure!(actions.lock().unwrap().is_empty(),"wheel dispatched a seek");
        wait(p,rt,c,3300).await?;let returned=shot(p,c,out,"browse-auto-return")?;
        anyhow::ensure!(returned["browsing"]==false&&returned["offset"]==0.,"idle release did not return to following");
        anyhow::ensure!(rows(&returned,"target")!=targets,"release retained the old reading anchor");
        rt.app().playback().pause()?;
        let pcm=pump.receipt()?;drop(pump);
        // Test release semantics on the actual context menu, including repeated MV adjustment.
        p.update(c,|v,_,cx|v.page.update(cx,|v,cx|{v.model.movie.active_track=true;v.model.movie.available=true;v.model.movie.enabled=true;cx.notify();}))?;
        let outside=point(px(20.),px(200.));let menu_at=point(px(550.),px(140.));
        pointer(p,c,menu_at,"down",MouseButton::Right)?;pointer(p,c,menu_at,"up",MouseButton::Right)?;
        let earlier=center(c,"pm-mv-earlier")?;
        pointer(p,c,earlier,"move",MouseButton::Left)?;pointer(p,c,earlier,"down",MouseButton::Left)?;
        anyhow::ensure!(actions.lock().unwrap().is_empty(),"menu executed on press");
        pointer(p,c,outside,"drag",MouseButton::Left)?;pointer(p,c,outside,"up",MouseButton::Left)?;
        anyhow::ensure!(actions.lock().unwrap().is_empty(),"menu executed after drag out");
        shot(p,c,out,"menu-drag-cancelled")?;
        pointer(p,c,earlier,"move",MouseButton::Left)?;pointer(p,c,earlier,"down",MouseButton::Left)?;pointer(p,c,earlier,"up",MouseButton::Left)?;
        anyhow::ensure!(std::mem::take(&mut *actions.lock().unwrap())==[PlayingMusicAction::AdjustMovieOffset(-0.5)],"menu release failed");
        for activation in ["enter","space"] {key(p,c,activation)?;anyhow::ensure!(std::mem::take(&mut *actions.lock().unwrap())==[PlayingMusicAction::AdjustMovieOffset(-0.5)],"menu {activation} failed");}
        let before_tab=c.update_window(p.into(),|_,w,cx|w.focused(cx))?;
        key(p,c,"tab")?;
        let after_tab=c.update_window(p.into(),|_,w,cx|w.focused(cx))?;
        anyhow::ensure!(before_tab.is_some()&&after_tab.is_some()&&before_tab!=after_tab,"production Tab handler did not move menu focus");
        shot(p,c,out,"menu-tab-focused")?;key(p,c,"enter")?;
        anyhow::ensure!(std::mem::take(&mut *actions.lock().unwrap())==[PlayingMusicAction::AdjustMovieOffset(0.5)],"Tab did not reach next menu button");
        key(p,c,"shift-tab")?;
        anyhow::ensure!(c.update_window(p.into(),|_,w,cx|w.focused(cx))?==before_tab,"Shift-Tab did not restore the previous menu button");
        key(p,c,"space")?;
        anyhow::ensure!(std::mem::take(&mut *actions.lock().unwrap())==[PlayingMusicAction::AdjustMovieOffset(-0.5)],"Shift-Tab menu Space failed");
        shot(p,c,out,"menu-keyboard")?;
        fs::write(out.join("browse-result.json"),serde_json::to_vec_pretty(&json!({"completed":true,"playingClock":true,"pcm":pcm,"focusExpanded":true,"browsingHeldAcrossLine":true,"springBrowse":true,"idleReturn":true,"menuReleaseAndCancel":true,"menuKeyboard":true,"menuTab":{"handler":"TwilightDesktopApp::handle_key_down","before":format!("{before_tab:?}"),"after":format!("{after_tab:?}"),"reverseRestored":true},"initial":started,"crossed":crossed,"returned":returned}))?)?;
        Ok::<_,anyhow::Error>(())
    }.await;
    if let Err(error)=&result {
        if let Ok(mut state)=shot(p,c,out,"browse-failure") {
            state["error"]=json!(error.to_string());state["actions"]=json!(format!("{:?}",*actions.lock().unwrap()));
            if let Ok(bytes)=serde_json::to_vec_pretty(&state){let _=fs::write(out.join("browse-failure.json"),bytes);}
        }
    }
    let _=rt.app().playback().pause();c.update_window(p.into(),|_,w,_|w.remove_window())?;result
}
