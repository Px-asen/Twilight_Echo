//! Production routes with actual WebView2 documents, bridge requests and native mounting.
use super::*;
use gpui::*;
use serde_json::{Value,json};
use std::{path::Path,rc::Rc,sync::mpsc};
use twilight_shell::{html_experience::{self,Mount,Placement},hub_pages::{HtmlBridgeSessionStatus,PluginAction}};
use twilight_win32::webview_host::WebViewHostCommand;
use super::wallpaper_movie::webview_experience as host;
const ID:&str="com.example.html-acceptance";
type H=WindowHandle<TwilightDesktopApp>;
async fn frame(h:H,c:&mut AsyncApp)->anyhow::Result<()> {
    c.background_executor().timer(Duration::from_millis(40)).await;
    c.update_window(h.into(),|_,w,c|{w.refresh();w.draw(c).clear(c);})?;Ok(())
}
async fn wait_mount(h:H,eid:&str,place:Placement,c:&mut AsyncApp)->anyhow::Result<Rc<Mount>> {
    for _ in 0..500 {
        frame(h,c).await?;
        if let Some(m)=html_experience::mounted().into_iter().find(|m|m.plugin_id==ID&&m.experience_id==eid&&m.placement==place) {
            if matches!(*m.status.borrow(),HtmlBridgeSessionStatus::Connected{..}) {return Ok(m)}
            if let HtmlBridgeSessionStatus::Error(e)|HtmlBridgeSessionStatus::Unavailable(e)=&*m.status.borrow(){anyhow::bail!("{eid}: {e}")}
        }
    }anyhow::bail!("{eid} mount timed out")
}
async fn recv<T>(h:H,rx:mpsc::Receiver<Result<T,String>>,c:&mut AsyncApp)->anyhow::Result<T> {
    for _ in 0..200 {match rx.try_recv(){Ok(r)=>return r.map_err(anyhow::Error::msg),Err(mpsc::TryRecvError::Disconnected)=>anyhow::bail!("WebView reply channel closed"),Err(mpsc::TryRecvError::Empty)=>{}}frame(h,c).await?;}anyhow::bail!("WebView reply timed out")
}
async fn eval(h:H,id:u64,script:&str,c:&mut AsyncApp)->anyhow::Result<Value> {
    let(tx,rx)=mpsc::channel();anyhow::ensure!(host::probe_send(id,WebViewHostCommand::EvaluateForTest{script:script.into(),reply:tx}),"missing session");recv(h,rx,c).await.map_err(|e|anyhow::anyhow!("session {id}, script {script}: {e}"))
}
async fn ready(h:H,m:&Mount,c:&mut AsyncApp)->anyhow::Result<Value> {
    for _ in 0..120 {let v=eval(h,m.id,"window.probe",c).await?;if v["ready"]==true{return Ok(v)}frame(h,c).await?;}
    anyhow::bail!("guest not ready: {}",eval(h,m.id,"window.probe",c).await?)
}
async fn capture(h:H,m:&Mount,out:&Path,name:&str,c:&mut AsyncApp)->anyhow::Result<()> {
    c.update_window(h.into(),|_,w,c|{w.draw(c).clear(c);w.render_to_image()?.save(out.join(format!("{name}-native.png")))?;Ok::<_,anyhow::Error>(())})??;
    capture_window(h,out,name,c).await?;
    eprintln!("html capture {name}: status={:?}, exited={}, sessions={}",m.status.borrow(),m.exited.get(),host::probe_sessions());
    let(tx,rx)=mpsc::channel();anyhow::ensure!(host::probe_send(m.id,WebViewHostCommand::CaptureForTest{reply:tx}));
    fs::write(out.join(format!("{name}-html.png")),recv(h,rx,c).await.map_err(|e|anyhow::anyhow!("capture {name}: {e}; status={:?}, exited={}, sessions={}",m.status.borrow(),m.exited.get(),host::probe_sessions()))?)?;
    let g=m.geometry.get().ok_or_else(||anyhow::anyhow!("no HTML geometry"))?;
    fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({"guest":eval(h,m.id,"window.probe",c).await?,"bounds":[g.bounds.origin.x.as_f32(),g.bounds.origin.y.as_f32(),g.bounds.size.width.as_f32(),g.bounds.size.height.as_f32()],"clip":[g.clip.origin.x.as_f32(),g.clip.origin.y.as_f32(),g.clip.size.width.as_f32(),g.clip.size.height.as_f32()]}))?)?;Ok(())
}
async fn capture_window(h:H,out:&Path,name:&str,c:&mut AsyncApp)->anyhow::Result<()> {
    let raw=c.update_window(h.into(),|_,w,_|crate::capture::extract_window_hwnd(w).unwrap().0 as usize)?;
    let path=out.join(format!("{name}-window.png"));
    c.background_executor().spawn(async move{
        use windows::Win32::UI::HiDpi::{GetWindowDpiAwarenessContext,SetThreadDpiAwarenessContext};
        let hwnd=windows::Win32::Foundation::HWND(raw as *mut _);
        let previous=unsafe{SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd))};
        let result=crate::capture::capture_client_to_png(hwnd,&path);
        unsafe{SetThreadDpiAwarenessContext(previous);}
        result
    }).await?;
    Ok(())
}
async fn open(h:H,rt:&Arc<TwilightRuntime>,eid:&str,c:&mut AsyncApp)->anyhow::Result<()> {
    let copy=rt.clone();let eid=eid.to_owned();
    let opened=c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{copy.open_plugin_experience_selected(ID,Some(&eid)).await})).await??;
    h.update(c,|a,_,_|push_event(&a.event_queue,AppEvent::PluginsDomainEvent(plugins_controller::Event::ExperienceOpened{plugin_id:ID.into(),plugin_name:"HTML 验收".into(),result:Ok(opened)})))?;Ok(())
}
pub(super) fn start(h:H,rt:Arc<TwilightRuntime>,out:PathBuf,done:Arc<Mutex<Option<anyhow::Result<()>>>>,cx:&mut App) {
    cx.spawn(async move|c|{
      let result=async {
        let copy=rt.clone();c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{copy.initialize_async().await})).await??;
        if std::env::var_os("TWILIGHT_GPUI_HTML_MANUAL").is_none(){super::navigation_motion_probe::resize(h,1264.,850.,c).await?;}
        anyhow::ensure!(host::probe_sessions()==0,"browser started before HTML mount");
        let source=out.join("fixture");fs::create_dir_all(source.join("ui"))?;
        for kind in ["page","panel","sidebar"] {fs::write(source.join(format!("ui/{kind}.html")),include_str!("../../../scripts/fixtures/html-experience/index.html").replace("{{KIND}}",kind))?;}
        fs::write(source.join("ui/ui.css"),include_str!("../../../scripts/fixtures/html-experience/ui.css"))?;
        fs::write(source.join("ui/ui.js"),include_str!("../../../scripts/fixtures/html-experience/ui.js"))?;
        fs::write(source.join("ui/bridge.js"),include_str!("../../../sdk/examples/full-interface/ui/bridge.js"))?;
        fs::write(source.join("plugin.json"),serde_json::to_vec_pretty(&json!({"id":ID,"name":"HTML 界面验收","version":"1.0.0","description":"隔离的通用 HTML 插件验收","author":"Twilight Echo","license":"Apache-2.0","type":["ui"],"apiVersion":4,"engines":{"twilightEcho":">=1.4.0-0"},"permissions":["ui:inject","settings"],"contributes":{"experiences":[{"id":"page","name":"听音工作台","entry":"ui/page.html","bridgeVersion":2,"launch":"page"},{"id":"panel","name":"听音面板","entry":"ui/panel.html","bridgeVersion":2,"launch":"panel"},{"id":"sidebar","name":"听音笔记","entry":"ui/sidebar.html","bridgeVersion":2,"launch":"sidebar","sidebar":{"height":240}}]}}))?)?;
        rt.app().update_settings(|s|s.developer_mode=true)?;
        let copy=rt.clone();c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{copy.plugin_manager().install_dev_directory(&source,true).await})).await??;
        unsafe{std::env::set_var("TWILIGHT_DISABLE_WEBVIEW2","1");}
        open(h,&rt,"page",c).await?;
        let mut unavailable=None;
        for _ in 0..100 {frame(h,c).await?;unavailable=html_experience::mounted().into_iter().find(|m|m.plugin_id==ID&&m.experience_id=="page"&&matches!(*m.status.borrow(),HtmlBridgeSessionStatus::Unavailable(_)));if unavailable.is_some(){break}}
        let unavailable=unavailable.ok_or_else(||anyhow::anyhow!("missing-runtime status"))?;
        anyhow::ensure!(host::probe_sessions()==0,"browser started with disabled runtime");
        unsafe{std::env::remove_var("TWILIGHT_DISABLE_WEBVIEW2");}unavailable.retry.set(true);drop(unavailable);
        let page=wait_mount(h,"page",Placement::Page,c).await?;
        let v=ready(h,&page,c).await?;anyhow::ensure!(v["denied"]==true,"permission guard {v}");
        anyhow::ensure!(!v["capabilities"]["methods"].as_array().unwrap().iter().any(|m|m=="player.pause"));
        // Enter the child through the native focus proxy, then check the actual
        // document focus. Reverse entry exercises WebView2's last-tab-stop path.
        c.update_window(h.into(),|_,w,cx|w.focus(&page.focus,cx))?;
        for _ in 0..100 {frame(h,c).await?;if eval(h,page.id,"document.activeElement.id",c).await?=="note"{break}}
        anyhow::ensure!(eval(h,page.id,"document.activeElement.id",c).await?=="note","native focus did not enter first HTML control");
        page.focus_request.set(Some(true));
        for _ in 0..100 {frame(h,c).await?;if eval(h,page.id,"document.activeElement.id",c).await?=="exit"{break}}
        anyhow::ensure!(eval(h,page.id,"document.activeElement.id",c).await?=="exit","reverse focus did not enter last HTML control");
        eval(h,page.id,"document.querySelector('#increment').click()",c).await?;
        for _ in 0..100 {if eval(h,page.id,"window.probe.persisted",c).await?==true{break}frame(h,c).await?;}
        anyhow::ensure!(eval(h,page.id,"window.probe.count",c).await?==1);
        capture(h,&page,&out,"01-page",c).await?;
        // Optional foreground inspection uses the same production mount and private profile.
        if std::env::var_os("TWILIGHT_GPUI_HTML_MANUAL").is_some() {
            fs::write(out.join("manual-ready.txt"),"page ready")?;
            while !out.join("manual-continue.txt").is_file(){frame(h,c).await?;}
        }
        super::navigation_motion_probe::resize(h,1040.,720.,c).await?;frame(h,c).await?;
        let mut width=0.;
        for _ in 0..100 {width=eval(h,page.id,"innerWidth",c).await?.as_f64().unwrap();if (width-page.geometry.get().unwrap().bounds.size.width.as_f32() as f64).abs()<2.{break}frame(h,c).await?;}
        anyhow::ensure!((width-page.geometry.get().unwrap().bounds.size.width.as_f32() as f64).abs()<2.,"browser resize {width}");
        capture(h,&page,&out,"02-resized",c).await?;
        let expected_count=eval(h,page.id,"window.probe.count",c).await?;
        eval(h,page.id,"document.querySelector('#exit').click()",c).await?;drop(page);
        for _ in 0..100 {frame(h,c).await?;if host::probe_sessions()==0{break}}
        anyhow::ensure!(host::probe_sessions()==0,"host.exit did not release child");
        open(h,&rt,"page",c).await?;let page=wait_mount(h,"page",Placement::Page,c).await?;
        anyhow::ensure!(ready(h,&page,c).await?["count"]==expected_count,"preferences lost on reopen");
        h.update(c,|a,_,cx|a.handle_plugin_action(PluginAction::ClosePluginExperience,cx))?;drop(page);
        for _ in 0..5{frame(h,c).await?;}
        open(h,&rt,"panel",c).await?;let panel=wait_mount(h,"panel",Placement::Panel,c).await?;ready(h,&panel,c).await?;
        capture(h,&panel,&out,"03-panel",c).await?;
        h.update(c,|a,_,cx|a.close_experience_flyout(cx))?;drop(panel);
        for _ in 0..15 {frame(h,c).await?;}
        h.update(c,|a,w,cx|{let mut theme=ActiveThemeState::for_window(w,cx).unwrap().clone();theme.runtime.modes.navigation.get_or_insert_with(Default::default).style=Some(twilight_theme::ThemeNavigationStyle::Expanded);ActiveThemeState::set_window_theme(w.window_handle().window_id(),theme.clone(),cx);cx.set_global(theme);a.shell.update(cx,|s,cx|{s.model.menu_open=true;cx.notify()});a.refresh_sidebar_widgets(cx);})?;
        let sidebar=wait_mount(h,"sidebar",Placement::Sidebar,c).await?;ready(h,&sidebar,c).await?;capture(h,&sidebar,&out,"04-sidebar",c).await?;
        let copy=rt.clone();c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{copy.set_plugin_enabled_and_sync(ID,false).await})).await??;
        h.update(c,|a,_,cx|{a.refresh_sidebar_widgets(cx);a.handle_plugins_domain_event(plugins_controller::Event::HydratePlugins,cx);})?;drop(sidebar);
        for _ in 0..100 {frame(h,c).await?;if host::probe_sessions()==0{break}}
        anyhow::ensure!(host::probe_sessions()==0,"disable retained browser");
        // A locally customized SDK page must run its original JS, including real
        // library data and host settings, rather than taking the reviewed adapter.
        eprintln!("html probe: generic routes passed; seeding SDK");
        super::sdk_collection::probe::seed(&rt,&out)?;
        rt.choose_metadata_setup(false).await?;
        let sdk=out.join("custom-sdk");fs::create_dir_all(sdk.join("ui"))?;
        let source=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/examples/full-interface");
        fs::copy(source.join("plugin.json"),sdk.join("plugin.json"))?;
        for file in ["index.html","app.js","app.css","bridge.js"] {fs::copy(source.join("ui").join(file),sdk.join("ui").join(file))?;}
        let css=sdk.join("ui/app.css");fs::write(&css,fs::read_to_string(&css)?+"\nh1 { color: #235c4c; }\n")?;
        let copy=rt.clone();c.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{copy.plugin_manager().install_dev_directory(&sdk,true).await})).await??;
        h.update(c,|a,_,cx|a.handle_plugin_action(PluginAction::OpenPluginExperience("com.example.full-interface".into()),cx))?;
        let mut sdk_mount=None;
        for _ in 0..400 {frame(h,c).await?;sdk_mount=html_experience::mounted().into_iter().find(|m|m.plugin_id=="com.example.full-interface"&&matches!(*m.status.borrow(),HtmlBridgeSessionStatus::Connected{..}));if sdk_mount.is_some(){break}}
        eprintln!("html probe: SDK connected");
        let sdk_mount=sdk_mount.ok_or_else(||anyhow::anyhow!("custom SDK did not mount"))?;
        let covers=rt.app().paths().cover_cache_dir.clone();fs::create_dir_all(&covers)?;
        image::RgbaImage::from_pixel(8,8,image::Rgba([35,92,76,255])).save(covers.join("html-fixture.png"))?;
        eval(h,sdk_mount.id,"window.coverCheck=false;let probeImage=new Image();probeImage.onload=()=>window.coverCheck=probeImage.naturalWidth===8;probeImage.src=location.origin+'/_covers/html-fixture.png'",c).await?;
        for _ in 0..100{if eval(h,sdk_mount.id,"window.coverCheck",c).await?==true{break}frame(h,c).await?;}
        anyhow::ensure!(eval(h,sdk_mount.id,"window.coverCheck",c).await?==true,"host artwork failed");
        for _ in 0..150 {if eval(h,sdk_mount.id,"document.querySelectorAll('.album').length",c).await?==24{break}frame(h,c).await?;}
        anyhow::ensure!(eval(h,sdk_mount.id,"document.querySelectorAll('.album').length",c).await?==24,"custom SDK: {}",eval(h,sdk_mount.id,"document.querySelector('#error').textContent",c).await?);
        eval(h,sdk_mount.id,"document.querySelector('.album').click()",c).await?;
        for _ in 0..100 {if eval(h,sdk_mount.id,"document.querySelectorAll('#tracks button').length",c).await?==2{break}frame(h,c).await?;}
        anyhow::ensure!(eval(h,sdk_mount.id,"document.querySelectorAll('#tracks button').length",c).await?==2);
        eprintln!("html probe: SDK albums and details passed");
        capture(h,&sdk_mount,&out,"05-custom-sdk",c).await?;
        eval(h,sdk_mount.id,"document.querySelector('#settings').click()",c).await?;
        for _ in 0..100 {frame(h,c).await?;if h.update(c,|a,_,_|a.shared.lock().unwrap().active_tool==Some(TitleBarTool::Settings))?{break}}
        anyhow::ensure!(h.update(c,|a,_,_|a.shared.lock().unwrap().active_tool==Some(TitleBarTool::Settings))?,"HTML host.panel did not open settings");
        for _ in 0..15 {frame(h,c).await?;}
        capture_window(h,&out,"06-host-settings",c).await?;
        h.update(c,|a,_,cx|{a.open_rhine_console(None,cx);a.handle_plugin_action(PluginAction::ClosePluginExperience,cx);})?;drop(sdk_mount);
        for _ in 0..100 {frame(h,c).await?;if host::probe_sessions()==0{break}}
        anyhow::ensure!(host::probe_sessions()==0,"closing SDK retained browser");
        fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"page":true,"panel":true,"sidebar":true,"rpc":true,"permissions":true,"preferencesReopen":true,"resize":true,"hostExit":true,"disable":true,"missingRuntimeRetry":true,"customSdkAlbums":24,"albumTracks":2,"hostSettings":true,"hostArtwork":true,"nativeFocusEntry":true,"reverseFocusEntry":true,"closedSessions":0}))?)?;
        Ok::<_,anyhow::Error>(())
      }.await;
      if let Err(e)=&result {let _=fs::write(out.join("failure.txt"),format!("{e:#}"));}
      let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|c|c.quit());
    }).detach();
}
