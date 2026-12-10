//! Controlled local pages, real WebView2 rendering, hidden GPUI capture, and durable state.
use super::super::wallpaper_movie::native_page;
use super::*;
use twilight_win32::webview_host::WallpaperWebViewCommand as W;

async fn observed(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    native_page::probe_command(W::Inspect);
    for _ in 0..3 {
        frame(h, cx).await?;
    }
    Ok(native_page::probe_snapshot())
}
async fn ready(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    kind: &str,
) -> anyhow::Result<serde_json::Value> {
    let end = Instant::now() + Duration::from_secs(25);
    loop {
        let value = observed(h, cx).await?;
        if value["kind"] == kind
            && value["frames"].as_u64().unwrap_or(0) > 2
            && value["observed"]["url"].is_string()
            && (kind != "web"
                || value["observed"]["attributes"]["data-frames"]
                    .as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0)
                    > 3)
        {
            anyhow::ensure!(value["error"].is_null(), "page error: {value}");
            return Ok(value);
        }
        anyhow::ensure!(Instant::now() < end, "page never ready: {value}")
    }
}
async fn mini_ready(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    width: i32,
    height: i32,
) -> anyhow::Result<serde_json::Value> {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let o = native_page::probe_mini();
        frame(h, cx).await?;
        if o["frames"].as_u64().unwrap_or(0) > 2
            && o["observed"]["viewport"] == serde_json::json!([width, height])
            && o["frameSize"] == serde_json::json!([width, height])
        {
            anyhow::ensure!(o["error"].is_null(), "mini wallpaper error: {o}");
            return Ok(o);
        }
        anyhow::ensure!(Instant::now() < end, "mini viewport not ready: {o}")
    }
}
fn create_mini(
    cx: &mut AsyncApp,
) -> anyhow::Result<WindowHandle<twilight_windows::MiniPlayerWindow>> {
    Ok(cx.update(|cx| {
        let settings = twilight_windows::MiniPlayerSettings::default();
        let work = twilight_windows::LogicalRect::new(0, 0, 1200, 850);
        let mut options = twilight_windows::MiniPlayerWindow::window_options(&settings, work);
        options.show = false;
        options.focus = false;
        cx.open_window_sync(options, |_, cx| {
            cx.new(|_| twilight_windows::MiniPlayerWindow::new(settings, work, Default::default()))
        })
    })?)
}
async fn invoke(
    h: WindowHandle<TwilightDesktopApp>,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
    command: &str,
    args: serde_json::Value,
) -> anyhow::Result<serde_json::Value> {
    let runtime = rt.clone();
    let command = command.to_owned();
    let response = cx
        .background_executor()
        .spawn(async move {
            tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(runtime.invoke_plugin_command(ID, &command, &[args]))
        })
        .await?;
    let value = response.clone();
    h.update(cx, |v, w, cx| {
        v.handle_settings_domain_event(
            super::super::settings_controller::Event::PluginCommandDone(
                format!("{ID}:we-appearance"),
                Ok(value),
            ),
            w,
            cx,
        )
    })?;
    frame(h, cx).await?;
    Ok(response)
}
pub fn phase(out: PathBuf, first: bool) -> anyhow::Result<()> {
    let profile = out.join("profile");
    let fixtures = out.join("fixtures");
    let shots = out.join(if first { "set" } else { "reopen" });
    fs::create_dir(&shots)?;
    if first {
        fs::create_dir(&profile)?;
    }
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        std::env::set_var("TWILIGHT_WE_BRIDGE_URL", "http://127.0.0.1:9");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let ex = tokio::runtime::Runtime::new()?;
    let rt = ex.block_on(async {
        let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
        cfg.offline_bilibili_fixture = true;
        cfg.bundled_plugins_dir = None;
        let runtime = TwilightRuntime::new(cfg)?;
        if first {
            let archive = out.join("source.tep");
            fs::write(
                &archive,
                include_bytes!(
                    "../../twilight-plugins/tests/fixtures/wallpaper-engine-2.1.0/provider.tep"
                ),
            )?;
            runtime
                .plugin_manager()
                .install_tep_package(&archive, true)
                .await?;
            runtime.app().update_settings(|s| {
                s.onboarding_completed = true;
                s.watch_library = false;
            })?;
        }
        runtime.plugin_manager().discover_plugins().await?;
        runtime.plugin_manager().ensure_plugin_active(ID).await?;
        if first {
            runtime
                .invoke_plugin_command(
                    ID,
                    "we.settings.save",
                    &[serde_json::json!({"action":"refresh","extraDir":fixtures})],
                )
                .await?;
        }
        Ok::<_, anyhow::Error>(runtime)
    })?;
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move|cx|{let finish=async{
            let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
            let raw=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            native_page::probe_parent(raw as isize);
            cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(raw,1200,850)}).await?;
            let show=|cx:&mut AsyncApp|h.update(cx,|v,w,cx|{v.set_active_tool(Some(TitleBarTool::Settings),cx);v.dispatch_settings_event(AppEvent::SettingsTarget(SettingsSectionKey::Appearance,Some("we-wallpaper".into())),w,cx)});
            let leave=|cx:&mut AsyncApp|h.update(cx,|v,_,cx|v.navigate_to_page("plugins",cx));
            show(cx)?;see(h,cx,"we-picker-submit").await?;
            let form=invoke(h,&rt,cx,"we.appearance.open",serde_json::json!({})).await?;
            let options=form["fields"].as_array().unwrap().iter().find(|f|f["key"]=="wallpaper").unwrap()["options"].as_array().unwrap();
            let find=|prefix:&str|options.iter().find(|o|o["label"].as_str().unwrap().starts_with(prefix)).unwrap()["value"].as_str().unwrap().to_owned();
            let web=find("网页");let scene=find("场景");let application=find("应用 · 仅");let missing=find("应用 · 缺");
            let mut evidence=serde_json::Map::new();
            if first{
                invoke(h,&rt,cx,"we.appearance.apply",serde_json::json!({"wallpaper":web,"scrim":"20","fit":"cover","quality":"720"})).await?;
                let first=ready(h,cx,"web").await?;evidence.insert("web-first".into(),first);
                let mini=create_mini(cx)?;
                let mini_raw=mini.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
                cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(mini_raw,440,184)}).await?;
                h.update(cx,|v,_,_|v.mini_player_win=Some(mini))?;
                let mini_observed=mini_ready(h,cx,440,184).await?;anyhow::ensure!(mini_observed["observed"]["attributes"]["data-layout"]=="mini","mini media query failed: {mini_observed}");evidence.insert("mini-viewport".into(),mini_observed);
                let main_observed=observed(h,cx).await?;anyhow::ensure!(main_observed["observed"]["attributes"]["data-layout"]=="main","main viewport was resized by mini: {main_observed}");
                cx.update_window(mini.into(),|_,w,cx|{hidden(w)?;w.draw(cx).clear(cx);w.render_to_image()?.save(shots.join("gpui-mini-wallpaper.png"))?;Ok::<_,anyhow::Error>(())})??;
                invoke(h,&rt,cx,"we.appearance.coverage",serde_json::json!({"miniCover":false})).await?;for _ in 0..2{frame(h,cx).await?;}
                anyhow::ensure!(mini.update(cx,|v,_,_|v.wallpaper_surface.is_none())?&&native_page::probe_mini().is_null(),"mini-cover off did not release browser/texture");
                cx.update_window(mini.into(),|_,w,cx|{hidden(w)?;w.draw(cx).clear(cx);w.render_to_image()?.save(shots.join("gpui-mini-wallpaper-off.png"))?;Ok::<_,anyhow::Error>(())})??;
                invoke(h,&rt,cx,"we.appearance.coverage",serde_json::json!({"miniCover":true})).await?;
                mini_ready(h,cx,440,184).await?;
                cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(mini_raw,360,88)}).await?;
                let narrow=mini_ready(h,cx,360,88).await?;evidence.insert("mini-compact-viewport".into(),narrow);
                cx.update_window(mini.into(),|_,w,cx|{hidden(w)?;w.draw(cx).clear(cx);w.render_to_image()?.save(shots.join("gpui-mini-compact.png"))?;Ok::<_,anyhow::Error>(())})??;
                invoke(h,&rt,cx,"we.appearance.pause",serde_json::json!({})).await?;for _ in 0..3{frame(h,cx).await?;}let paused_mini=native_page::probe_mini();for _ in 0..3{frame(h,cx).await?;}let still=native_page::probe_mini();anyhow::ensure!(paused_mini["paused"]==true&&paused_mini["frames"]==still["frames"],"mini pause did not freeze capture: {paused_mini} / {still}");evidence.insert("mini-paused".into(),still);
                cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(mini_raw,440,184)}).await?;
                let resized=mini_ready(h,cx,440,184).await?;anyhow::ensure!(resized["frames"].as_u64()>paused_mini["frames"].as_u64(),"paused resize did not refresh capture: {resized}");evidence.insert("mini-paused-resized".into(),resized);
                cx.update_window(mini.into(),|_,w,cx|{hidden(w)?;w.draw(cx).clear(cx);w.render_to_image()?.save(shots.join("gpui-mini-paused-resized.png"))?;Ok::<_,anyhow::Error>(())})??;
                invoke(h,&rt,cx,"we.appearance.pause",serde_json::json!({})).await?;
                h.update(cx,|v,_,_|v.mini_player_win=None)?;mini.update(cx,|_,w,_|w.remove_window())?;frame(h,cx).await?;anyhow::ensure!(native_page::probe_mini().is_null(),"mini close retained browser");
                let mini=create_mini(cx)?;let mini_raw=mini.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
                cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(mini_raw,440,184)}).await?;h.update(cx,|v,_,_|v.mini_player_win=Some(mini))?;let reopened=mini_ready(h,cx,440,184).await?;evidence.insert("mini-reopened".into(),reopened);

                leave(cx)?;frame(h,cx).await?;snap(h,cx,&shots,"web")?;
                show(cx)?;see(h,cx,"we-picker-submit").await?;snap(h,cx,&shots,"web-properties")?;
                let color_owner=format!("{ID}:we-appearance");h.update(cx,|v,_,_|{let mut g=v.shared.lock().unwrap();let f=g.settings_workspace.plugin_forms.iter_mut().find(|f|f.is_wallpaper_picker()).unwrap();f.open_select_key=Some(format!("{color_owner}:color:wep.1"));})?;frame(h,cx).await?;
                snap(h,cx,&shots,"color-editor")?;
                h.update(cx,|v,w,cx|v.handle_settings_domain_event(super::super::settings_controller::Event::PluginFieldChanged(color_owner.clone(),"wep.1".into(),"#1f59cc".into()),w,cx))?;frame(h,cx).await?;
                anyhow::ensure!(h.update(cx,|v,_,_|v.shared.lock().unwrap().settings_workspace.plugin_forms.iter().find(|f|f.is_wallpaper_picker()).unwrap().open_select_key.is_some())?,"color editor closed while adjusting");
                h.update(cx,|v,_,_|{let mut g=v.shared.lock().unwrap();let f=g.settings_workspace.plugin_forms.iter_mut().find(|f|f.is_wallpaper_picker()).unwrap();f.open_select_key=None;})?;
                // Native setting events exercise the same typed field/command pipeline as pointer controls.
                let owner=format!("{ID}:we-appearance");
                h.update(cx,|v,w,cx|v.handle_settings_domain_event(super::super::settings_controller::Event::PluginFieldChanged(owner.clone(),"wep.4".into(),"\"1\"".into()),w,cx))?;
                let end=Instant::now()+Duration::from_secs(10);loop{let o=observed(h,cx).await?;if o["observed"]["attributes"]["data-mode-type"]=="string"{evidence.insert("typed-combo".into(),o);break}anyhow::ensure!(Instant::now()<end,"typed combo did not arrive: {o}")}
                invoke(h,&rt,cx,"we.appearance.properties",serde_json::json!({"wep.1":"#22bb88","wep.3":"0.8"})).await?;leave(cx)?;let o=observed(h,cx).await?;snap(h,cx,&shots,"web-properties-applied")?;evidence.insert("web-properties".into(),o);
                invoke(h,&rt,cx,"we.appearance.interact",serde_json::json!({})).await?;let o=observed(h,cx).await?;anyhow::ensure!(o["interactive"]==true&&o["observed"]["exit"]==true,"interaction failed: {o}");
                native_page::probe_command(W::ClickElement("change".into()));let o=observed(h,cx).await?;anyhow::ensure!(o["observed"]["attributes"]["data-clicked"]=="1","web click not handled: {o}");native_page::probe_capture(&shots.join("webview-interactive.png"))?;evidence.insert("web-click".into(),o);
                native_page::probe_command(W::ClickElement("__twilight_we_exit".into()));for _ in 0..4{frame(h,cx).await?;}let o=observed(h,cx).await?;anyhow::ensure!(o["interactive"]==false,"exit did not reach plugin: {o}");snap(h,cx,&shots,"web-clicked")?;
                invoke(h,&rt,cx,"we.appearance.apply",serde_json::json!({"wallpaper":scene,"scrim":"20","fit":"contain","quality":"720"})).await?;
                let mut o=ready(h,cx,"scene").await?;let end=Instant::now()+Duration::from_secs(20);while !o["observed"]["stats"].is_object(){o=observed(h,cx).await?;anyhow::ensure!(Instant::now()<end,"scene stats missing: {o}")}
                anyhow::ensure!(o["observed"]["fallback"]==false,"scene fallback is not acceptance: {o}");
                let scene_mini=mini_ready(h,cx,1280,720).await?;anyhow::ensure!(scene_mini["observed"]["fallback"]==false&&scene_mini["observed"]["state"]["type"]=="scene","mini scene failed: {scene_mini}");evidence.insert("mini-scene".into(),scene_mini);
                cx.update_window(mini.into(),|_,w,cx|{hidden(w)?;w.draw(cx).clear(cx);w.render_to_image()?.save(shots.join("gpui-mini-scene.png"))?;Ok::<_,anyhow::Error>(())})??;evidence.insert("scene-first".into(),o);snap(h,cx,&shots,"scene")?;
                invoke(h,&rt,cx,"we.appearance.properties",serde_json::json!({"wep.1":"#ff4488"})).await?;let o=observed(h,cx).await?;evidence.insert("scene-properties".into(),o);snap(h,cx,&shots,"scene-properties-applied")?;
                invoke(h,&rt,cx,"we.appearance.pause",serde_json::json!({})).await?;let a=observed(h,cx).await?;let b=observed(h,cx).await?;anyhow::ensure!(a["observed"]["state"]["paused"]==true&&a["frames"]==b["frames"],"scene pause failed: {a} / {b}");evidence.insert("scene-paused".into(),b);snap(h,cx,&shots,"scene-paused")?;
                invoke(h,&rt,cx,"we.appearance.pause",serde_json::json!({})).await?;let o=observed(h,cx).await?;anyhow::ensure!(o["observed"]["state"]["paused"]==false,"scene resume failed: {o}");
                invoke(h,&rt,cx,"we.appearance.resetProperties",serde_json::json!({})).await?;
                let reset=observed(h,cx).await?;anyhow::ensure!(reset["observed"]["properties"]["tint"]["y"]==1.0,"scene reset failed: {reset}");evidence.insert("scene-reset".into(),reset);
                invoke(h,&rt,cx,"we.appearance.apply",serde_json::json!({"wallpaper":application,"fit":"contain","scrim":"0"})).await?;let o=ready(h,cx,"application").await?;anyhow::ensure!(o["observed"]["background"]=="rgb(0, 0, 0)","preview letterbox background: {o}");evidence.insert("application".into(),o);snap(h,cx,&shots,"application-preview")?;
                let runtime=rt.clone();let err=cx.background_executor().spawn(async move{tokio::runtime::Runtime::new().unwrap().block_on(runtime.invoke_plugin_command(ID,"we.appearance.apply",&[serde_json::json!({"wallpaper":missing})]))}).await;anyhow::ensure!(err.is_err(),"missing preview unexpectedly accepted");evidence.insert("missing-preview".into(),serde_json::json!(err.unwrap_err().to_string()));
                invoke(h,&rt,cx,"we.appearance.stop",serde_json::json!({})).await?;frame(h,cx).await?;anyhow::ensure!(native_page::probe_snapshot().is_null(),"stop left browser alive");anyhow::ensure!(h.update(cx,|v,_,_|!v.shared.lock().unwrap().appearance_workspace.background_customizer.wallpaper_active)?,"stop left UI active");snap(h,cx,&shots,"stopped")?;
                invoke(h,&rt,cx,"we.appearance.apply",serde_json::json!({"wallpaper":web,"fit":"cover","quality":"720","scrim":"20"})).await?;ready(h,cx,"web").await?;
                h.update(cx,|v,_,_|v.mini_player_win=None)?;mini.update(cx,|_,w,_|w.remove_window())?;frame(h,cx).await?;anyhow::ensure!(native_page::probe_mini().is_null(),"final mini release failed");
            }else{
                let o=ready(h,cx,"web").await?;anyhow::ensure!(o["observed"]["attributes"]["data-mode-type"]=="string","typed property did not restore: {o}");evidence.insert("restored".into(),o);leave(cx)?;frame(h,cx).await?;snap(h,cx,&shots,"web-restored")?;
                let runtime=rt.clone();cx.background_executor().spawn(async move{tokio::runtime::Runtime::new().unwrap().block_on(runtime.plugin_manager().set_plugin_enabled(ID,false))}).await?;frame(h,cx).await?;anyhow::ensure!(native_page::probe_snapshot().is_null(),"disable left browser alive");snap(h,cx,&shots,"disabled")?;
            }
            fs::write(shots.join("evidence.json"),serde_json::to_vec_pretty(&serde_json::json!({"passed":true,"operations":evidence}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;
        // Release the browser threads and plugin pipe readers before the initial Tokio runtime
        // drops. The set phase intentionally keeps its saved wallpaper active for reopen.
        cx.update(|_|native_page::probe_close());
        let shutdown=cx.background_executor().spawn(async move{
            tokio::runtime::Runtime::new().unwrap().block_on(rt.shutdown_async())
        }).await.map_err(anyhow::Error::from);
        cx.update(|_|native_page::probe_close());
        *done.lock().unwrap()=Some(finish.and(shutdown));cx.update(|cx|cx.quit());}).detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("wallpaper page probe incomplete"))?
}
