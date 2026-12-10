//! No real user profile, Steam, OS input or desktop wallpaper effects; capture the hidden GPUI renderer.
use super::plugins_controller::PLUGIN_OVERLAY_STORE;
use super::{
    lyrics_settings_probe::{click, frame, hidden},
    *,
};
use gpui::AsyncApp;
use twilight_shell::hub_pages::PluginModalState;
#[path = "../../twilight-gpu-fx/tests/support/mv_fixture.rs"]
mod clip_fixture;
const ID: &str = "com.twilightecho.tool.wallpaper-engine";
async fn see(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    key: &str,
) -> anyhow::Result<()> {
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        frame(h, cx).await?;
        if cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key(key)
        }) {
            return Ok(());
        }
        anyhow::ensure!(Instant::now() < until, "missing {key}")
    }
}
fn snap(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    path: &std::path::Path,
    name: &str,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, _| {
        hidden(w)?;
        w.render_to_image()?
            .save(path.join(format!("gpui-{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn modal() -> anyhow::Result<twilight_shell::hub_pages::PluginSettingsModalState> {
    match PLUGIN_OVERLAY_STORE.read().active_modal.clone() {
        Some(PluginModalState::Settings(m)) if m.form.is_some() => Ok(m),
        _ => anyhow::bail!("no wallpaper form"),
    }
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    let id = ID;
    fs::create_dir(&out)?;
    let profile = tempfile::tempdir()?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.path());
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let extra = profile.path().join("sample-wallpapers");
    let video = extra.join("影片");
    let web = extra.join("网页");
    fs::create_dir_all(&video)?;
    fs::create_dir_all(&web)?;
    let film = video.join("clip.mp4");
    std::thread::spawn(move || clip_fixture::clip(&film))
        .join()
        .map_err(|_| anyhow::anyhow!("fixture encoder stopped"))??;
    fs::write(
        video.join("project.json"),
        r#"{"type":"video","title":"色彩练习","file":"clip.mp4"}"#,
    )?;
    fs::write(
        web.join("project.json"),
        r#"{"type":"web","title":"网页样例","file":"index.html"}"#,
    )?;
    let ex = tokio::runtime::Runtime::new()?;
    let rt = ex.block_on(async {
        let archive = profile.path().join("WallpaperEngine-2.1.0.tep");
        fs::write(
            &archive,
            include_bytes!(
                "../../twilight-plugins/tests/fixtures/wallpaper-engine-2.1.0/provider.tep"
            ),
        )?;
        let mut config = twilight_core::TwilightRuntimeConfig::isolated(profile.path(), None);
        config.offline_bilibili_fixture = true;
        config.bundled_plugins_dir = None;
        let rt = TwilightRuntime::new(config)?;
        rt.app().update_settings(|s| {
            s.onboarding_completed = true;
            s.watch_library = false;
        })?;
        let installed = rt
            .plugin_manager()
            .install_tep_package(&archive, true)
            .await?;
        anyhow::ensure!(installed.id == ID && installed.version == "2.1.0");
        rt.plugin_manager().discover_plugins().await?;
        rt.plugin_manager().ensure_plugin_active(id).await?;
        Ok::<_, anyhow::Error>(rt)
    })?;
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).expect("fonts");
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move |cx| {
            let run = async {
                let h = cx.update(|cx| {
                    let mut opts = main_window_options(cx);
                    opts.show = false;
                    opts.focus = false;
                    cx.open_window_sync(opts, |w, cx| {
                        cx.new(|cx| TwilightDesktopApp::new(None, w, cx))
                    })
                })?;
                let raw = h.update(cx, |_, w, _| {
                    hidden(w)?;
                    Ok::<_, anyhow::Error>(
                        crate::capture::extract_window_hwnd(w).unwrap().0 as usize,
                    )
                })??;
                cx.background_executor()
                        .spawn(async move {
                            super::settings_navigation_probe::size_hidden(raw, 1120, 680)
                        })
                        .await?;
                h.update(cx,|v,w,cx|{
                    v.set_active_tool(Some(TitleBarTool::Settings),cx);
                    v.dispatch_settings_event(AppEvent::SettingsTarget(SettingsSectionKey::System,Some("plugin-settings".into())),w,cx);
                    v.handle_settings_domain_event(super::settings_controller::Event::System(twilight_ui::workspaces::settings_workspace::SystemSettingsCommand::TogglePluginSettings(true)),w,cx);
                })?;
                let save=format!("settings-plugin-{ID}-we-settings-submit");see(h,cx,&save).await?;
                for _ in 0..24{
                    let y=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements[&save][0][1]);
                    if (100.0..620.0).contains(&y){break}
                    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{position:gpui::point(px(825.),px(500.)),delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(if y>620.{-128.}else{128.}))),..Default::default()}),cx);Ok::<_,anyhow::Error>(())})??;
                    frame(h,cx).await?;
                }
                snap(h,cx,&out,"system-form")?;click(h,&save,cx)?;frame(h,cx).await?;
                let feedback=h.update(cx,|v,_,_|{let g=v.shared.lock().unwrap();g.settings_workspace.plugin_forms.iter().find(|f|f.plugin_id==ID).map(|f|f.feedback.clone()).unwrap_or_default()})?;
                anyhow::ensure!(feedback.contains("未找到选中壁纸"),"system settings did not run we.settings.save: {feedback}");
                snap(h,cx,&out,"system-failure")?;
                h.update(cx,|v,_,cx|{v.navigate_to_page("plugins",cx);v.handle_plugins_domain_event(super::plugins_controller::Event::HydratePlugins,cx)})?;
                h.update(cx,|v,_,cx|v.handle_plugin_action(PluginAction::UpdateSearch("Wallpaper Engine".into()),cx))?;
                let gear=format!("plug-set-{id}");see(h,cx,&gear).await?;click(h,&gear,cx)?;
                see(h,cx,"plug-set-opt-action-0").await?;
                let current=modal()?.form.unwrap();anyhow::ensure!(current.notice.as_deref().unwrap_or("").contains("未找到 Wallpaper Engine"));
                snap(h,cx,&out,"empty")?;
                let base=rt.clone();let original=cx.background_executor().spawn(async move{tokio::runtime::Runtime::new().unwrap().block_on(base.invoke_plugin_command(ID,"we.settings",&[]))}).await?;
                fs::write(out.join("empty-form.json"),serde_json::to_vec_pretty(&original)?)?;
                click(h,"plug-settings-save",cx)?;frame(h,cx).await?;
                let fail=modal()?.notice.unwrap_or_default();anyhow::ensure!(fail.contains("未找到选中壁纸"),"empty apply: {fail}");snap(h,cx,&out,"no-selection")?;
                h.update(cx,|v,_,cx|v.handle_plugin_action(PluginAction::UpdateSettingField{key:"extraDir".into(),value_json:serde_json::json!(extra).to_string()},cx))?;
                click(h,"plug-set-opt-action-1",cx)?;frame(h,cx).await?;click(h,"plug-settings-save",cx)?;frame(h,cx).await?;
                let fm=modal()?.form.unwrap();let choices=&fm.fields.iter().find(|f|f.key=="wallpaper").unwrap().options;
                anyhow::ensure!(choices.len()==2 && choices[0].label.contains("色彩练习"));snap(h,cx,&out,"scanned")?;
                click(h,"plug-set-opt-wallpaper-1",cx)?;frame(h,cx).await?;click(h,"plug-settings-save",cx)?;frame(h,cx).await?;
                anyhow::ensure!(modal()?.notice.unwrap_or_default().contains("壁纸资源不存在"),"missing web entry was not rejected");snap(h,cx,&out,"web-missing-entry")?;
                click(h,"plug-set-opt-wallpaper-0",cx)?;frame(h,cx).await?;
                click(h,"plug-settings-save",cx)?;frame(h,cx).await?;
                let applied=modal()?.notice.unwrap_or_default();anyhow::ensure!(applied.contains("已应用"),"{applied}");
                h.update(cx,|v,_,cx|{v.handle_plugin_action(PluginAction::ClosePluginModal,cx);v.navigate_to_page("plugins",cx);})?;
                let until=Instant::now()+Duration::from_secs(8);loop{frame(h,cx).await?;if h.update(cx,|v,_,_|v.plugins_domain.wallpaper.as_ref().is_some_and(|w|w.frames.load(std::sync::atomic::Ordering::Acquire)>2))? {break}anyhow::ensure!(Instant::now()<until,"no decoded video frames")}
                snap(h,cx,&out,"video")?;
                let bg=cx.background_executor().clone();let command=|action:&str| {let rt=rt.clone();let action=action.to_owned();bg.spawn(async move {tokio::runtime::Runtime::new().unwrap().block_on(rt.invoke_plugin_command(ID,"we.settings.save",&[serde_json::json!({"action":action})])).map_err(|e|anyhow::anyhow!("{e}"))})};
                command("pause").await?;frame(h,cx).await?;let count=|cx:&mut AsyncApp| h.update(cx,|v,_,_|v.plugins_domain.wallpaper.as_ref().map_or(0,|w|w.frames.load(std::sync::atomic::Ordering::Acquire)));
                let paused=count(cx)?;frame(h,cx).await?;anyhow::ensure!(count(cx)?==paused,"paused film advanced");snap(h,cx,&out,"paused")?;
                command("resume").await?;frame(h,cx).await?;anyhow::ensure!(count(cx)?>paused);
                command("stop").await?;frame(h,cx).await?;anyhow::ensure!(count(cx)?==0);
                fs::write(out.join("operations.json"),serde_json::to_vec_pretty(&serde_json::json!({"empty":fail,"apply":applied,"count":choices.len(),"pausedFrames":paused,"resumed":true,"stopped":true}))?)?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(run);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("search fixture incomplete"))?
}

/// Exercise initial selection and recovery in separate processes (driver: official_wallpaper_layout).
pub fn layout_phase(out:PathBuf,first:bool)->anyhow::Result<()> {
 use std::sync::atomic::Ordering;
 let profile=out.join("profile");let sample=out.join("samples");let shot=out.join(if first{"set"}else{"reopen"});
 fs::create_dir(&shot)?;
 if first{fs::create_dir(&profile)?;fs::create_dir(&sample)?;let film=sample.join("clip.mp4");std::thread::spawn(move||clip_fixture::clip(&film)).join().unwrap()?;fs::write(sample.join("project.json"),r#"{"type":"video","file":"clip.mp4","title":"色彩练习"}"#)?;}
 unsafe{std::env::set_var("TWILIGHT_GPUI_PROFILE",&profile);windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE);}
 let ex=tokio::runtime::Runtime::new()?;let rt=ex.block_on(async{
 let mut cfg=twilight_core::TwilightRuntimeConfig::isolated(&profile,None);cfg.offline_bilibili_fixture=true;let rt=TwilightRuntime::new(cfg)?;
 if first{let archive=out.join("source.tep");fs::write(&archive,include_bytes!("../../twilight-plugins/tests/fixtures/wallpaper-engine-2.1.0/provider.tep"))?;
 let m=rt.plugin_manager().install_tep_package(&archive,true).await?;anyhow::ensure!(m.id==ID);
 rt.app().update_settings(|s|{s.onboarding_completed=true;s.watch_library=false;})?;
 }
 rt.plugin_manager().discover_plugins().await?;rt.plugin_manager().ensure_plugin_active(ID).await?;
 if first{rt.invoke_plugin_command(ID,"we.settings.save",&[serde_json::json!({"action":"refresh","extraDir":sample})]).await?;}
 Ok::<_,anyhow::Error>(rt)
 })?;
 let result=Arc::new(Mutex::new(None));let done=result.clone();
 gpui_platform::application().run(move|cx|{
 gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());
 SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
 cx.spawn(async move|cx|{let finish=async{
 let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
 let raw=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
 cx.background_executor().spawn(async move{super::settings_navigation_probe::size_hidden(raw,1200,690)}).await?;
 let show=|cx:&mut AsyncApp|h.update(cx,|v,w,cx|{v.set_active_tool(Some(TitleBarTool::Settings),cx);v.dispatch_settings_event(AppEvent::SettingsTarget(SettingsSectionKey::Appearance,Some("we-wallpaper".into())),w,cx)});
 show(cx)?;see(h,cx,"we-picker-submit").await?;
 async fn reachable(h:WindowHandle<TwilightDesktopApp>,cx:&mut AsyncApp,id:&str)->anyhow::Result<()>{
 for _ in 0..35{frame(h,cx).await?;let b=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|r|r.first()).copied());let Some(b)=b else{continue};let y=b[1]+b[3]/2.;if (88.0..626.0).contains(&y){return Ok(())}
 cx.update_window(h.into(),|_,w,cx|{hidden(w)?;w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{position:gpui::point(px(1000.),px(480.)),delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(if y>626.{-116.}else{116.}))),..Default::default()}),cx);Ok::<_,anyhow::Error>(())})??;}
 anyhow::bail!("unreachable {id}")}
 async fn press(h:WindowHandle<TwilightDesktopApp>,cx:&mut AsyncApp,id:&str)->anyhow::Result<()>{reachable(h,cx,id).await?;click(h,id,cx)?;frame(h,cx).await}
 async fn option(h:WindowHandle<TwilightDesktopApp>,cx:&mut AsyncApp,key:&str,idx:usize)->anyhow::Result<()>{press(h,cx,&format!("we-picker-{key}-trigger")).await?;press(h,cx,&format!("we-picker-{key}-opt-{idx}")).await}
 async fn movie(h:WindowHandle<TwilightDesktopApp>,cx:&mut AsyncApp)->anyhow::Result<()>{let until=Instant::now()+Duration::from_secs(11);loop{frame(h,cx).await?;if h.update(cx,|v,_,_|v.plugins_domain.wallpaper.as_ref().is_some_and(|s|s.frames.load(Ordering::Acquire)>0))?{return Ok(())}anyhow::ensure!(Instant::now()<until,"video did not restore");}}
 let leave=|cx:&mut AsyncApp|h.update(cx,|v,_,cx|v.navigate_to_page("plugins",cx));
 if first{
 reachable(h,cx,"we-picker-submit").await?;snap(h,cx,&shot,"appearance-default")?;
 press(h,cx,"we-picker-submit").await?;movie(h,cx).await?;leave(cx)?;frame(h,cx).await?;snap(h,cx,&shot,"cover")?;
 show(cx)?;see(h,cx,"we-picker-fit-trigger").await?;
 option(h,cx,"fit",2).await?;press(h,cx,"we-picker-submit").await?;leave(cx)?;frame(h,cx).await?;snap(h,cx,&shot,"fill")?;
 show(cx)?;option(h,cx,"fit",1).await?;option(h,cx,"scrim",3).await?;option(h,cx,"quality",2).await?;press(h,cx,"we-picker-submit").await?;
 reachable(h,cx,"we-picker-track-zoom").await?;
 cx.update_window(h.into(),|_,w,cx|{hidden(w)?;let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements["we-picker-track-zoom"][0];let position=gpui::point(px(b[0]+b[2]/6.),px(b[1]+b[3]/2.));
 w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position,..Default::default()}),cx);
 w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent{button:gpui::MouseButton::Left,position,click_count:1,..Default::default()}),cx);
 w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent{button:gpui::MouseButton::Left,position,click_count:1,..Default::default()}),cx);Ok::<_,anyhow::Error>(())})??;frame(h,cx).await?;
 }else{movie(h,cx).await?;}
 let read=|cx:&mut AsyncApp|h.update(cx,|v,_,_|{let s=v.shared.lock().unwrap();let f=s.settings_workspace.plugin_forms.iter().find(|f|f.is_wallpaper_picker()).unwrap();
 serde_json::Value::Object(f.fields.iter().filter(|p|p.kind!=twilight_ui::workspaces::settings_workspace::PluginFieldKind::Button).map(|p|(p.key.clone(),serde_json::Value::String(p.value.clone()))).collect())});
 let state=read(cx)?;anyhow::ensure!(state["fit"]=="contain"&&state["scrim"]=="50"&&state["quality"]=="720","picker values: {state}");
 let clip=rt.plugin_manager().wallpaper_snapshot().flatten().ok_or_else(||anyhow::anyhow!("no active wallpaper"))?;
 anyhow::ensure!(clip.layout.fit=="contain"&&clip.layout.scrim==50.&&clip.layout.quality=="720"&&clip.layout.zoom==75.,"runtime layout: {:?}",clip.layout);
 reachable(h,cx,"we-picker-submit").await?;snap(h,cx,&shot,"appearance-contain")?;
 leave(cx)?;frame(h,cx).await?;snap(h,cx,&shot,"contain")?;fs::write(shot.join("state.json"),serde_json::to_vec_pretty(&state)?)?;
 Ok::<_,anyhow::Error>(())
 }.await;*done.lock().unwrap()=Some(finish);cx.update(|cx|cx.quit());}).detach();
 });
 result.lock().unwrap().take().ok_or_else(||anyhow::anyhow!("probe did not finish"))?
}

#[path="wallpaper_pages_probe.rs"]
mod pages;
pub use pages::phase as pages_phase;
