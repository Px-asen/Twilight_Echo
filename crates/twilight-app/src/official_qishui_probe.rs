#[path = "search_probe_input.rs"] mod search_input;
use super::lyrics_settings_probe::{click, frame, hidden};
use super::*;
use anyhow::{Context as _, ensure};
use gpui::AsyncApp;
use serde_json::{Value, json};
const ID: &str = "com.twilightecho.provider.qishui";
type H = WindowHandle<TwilightDesktopApp>;
async fn method(rt: &TwilightRuntime, name: &str, args: &[Value]) -> anyhow::Result<Value> {
    eprintln!("Qishui method: {name}");
    let res = tokio::time::timeout(
        Duration::from_secs(35),
        rt.plugin_manager()
            .invoke_provider(ID, "qishui", name, args, None),
    )
    .await
    .with_context(|| format!("Qishui provider timeout: {name}"))
    .and_then(|r| r.map_err(anyhow::Error::from));
    match &res {
        Ok(v) => eprintln!("Qishui {name} completed: {} bytes", v.to_string().len()),
        Err(e) => eprintln!("Qishui {name} failed: {e:#}"),
    }
    res
}
async fn wait(
    h: H,
    cx: &mut AsyncApp,
    why: &str,
    mut f: impl FnMut(&TwilightDesktopApp, &App) -> bool,
) -> anyhow::Result<()> {
    let start = Instant::now();
    loop {
        frame(h, cx).await?;
        if h.update(cx, |a, _, cx| f(a, cx))? {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(20) {
            let diag=h.update(cx,|a,_,_|{let s=a.shared.lock().unwrap();json!({"sources":s.streaming.search_status.sources,"warnings":s.streaming.search_status.warnings,"error":s.streaming.search_error,"action":s.streaming.search_status.action_error,"loading":s.streaming.search_loading,"rows":s.streaming.search_tracks.len()})})?;
            anyhow::bail!("{why}: {diag}")
        }
    }
}
fn snap(h: H, cx: &mut AsyncApp, out: &std::path::Path, name: &str) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
pub fn run(package: PathBuf, out: PathBuf) -> anyhow::Result<()> {
    run_scope(package, out, false)
}
pub fn probe_native_qr(package: PathBuf, out: PathBuf) -> anyhow::Result<()> {
    run_scope(package, out, true)
}
fn run_scope(package: PathBuf, out: PathBuf, qr_only: bool) -> anyhow::Result<()> {
    fs::create_dir(&out)?;
    let profile = out.join("profile");
    fs::create_dir(&profile)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
    }
    let exec = tokio::runtime::Runtime::new()?;
    let rt=exec.block_on(async{
   let manifest:Value=serde_json::from_slice(&fs::read(package.join("plugin.json"))?)?;
   ensure!(manifest["id"]==ID && manifest["version"]=="0.4.6","expected pinned Qishui package");
   let mut cfg=twilight_core::TwilightRuntimeConfig::isolated(&profile,None);
   cfg.bundled_plugins_dir=Some(profile.join("empty-bundled"));cfg.auto_activate_bundled_providers=false;
   cfg.offline_bilibili_fixture=true;cfg.native_engine=Some(Arc::new(twilight_core::tae::Engine::new()?));
   let rt=TwilightRuntime::new(cfg)?;
   let native=rt.app().playback().native().unwrap();let audio=twilight_core::tae::OutputConfig{output:twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),device_id:"48000/2".into(),..Default::default()};native.engine.set_output_backend(&audio.output)?;native.engine.set_output_device(&audio.device_id)?;native.engine.set_output_config(&audio)?;rt.app().playback().apply_output_config(audio)?;
   rt.app().update_settings(|s|{s.onboarding_completed=true;s.watch_library=false;s.smtc_enabled=false;s.online_lyrics_fallback=false;s.streaming_active_provider="qishui".into()})?;
   rt.plugin_manager().install_dev_directory(&package,true).await?;
   rt.plugin_manager().ensure_plugin_active(ID).await?;
   if qr_only {return Ok(rt)}
   let anonymous=method(&rt,"checkLogin",&[]).await?;ensure!(anonymous["loggedIn"]==false);
   let form=rt.invoke_plugin_command(ID,"qishui.settings",&[]).await?;ensure!(form["fields"].as_array().is_some_and(|v|v.iter().any(|f|f["value"]=="未登录")));
   let search=method(&rt,"searchSongs",&[json!("月光"),json!(30),json!(0)]).await?;
   let next=method(&rt,"searchSongs",&[json!("月光"),json!(30),json!(30)]).await?;
   let last=method(&rt,"searchSongs",&[json!("月光"),json!(30),json!(60)]).await?;
   ensure!(search["total"]==67 && search["items"][0]["id"]=="qishui:87400001" && next["items"][0]["id"]=="qishui:87400031" && last["items"].as_array().unwrap().len()==7);
   let playlists=method(&rt,"searchPlaylists",&[json!("月光"),json!(4),json!(0)]).await?;ensure!(playlists["items"].as_array().unwrap().len()==2);
   let list=method(&rt,"fetchPlaylistTracks",&[json!("441"),json!(true)]).await?;ensure!(list.as_array().unwrap().len()==67 && list[66]["id"]=="qishui:87400067");
   let discover=method(&rt,"fetchRecommendSongs",&[json!("discover")]).await?;ensure!(discover.as_array().is_some_and(|v|v.len()==4),"bad discover shelf: {discover}");
   let expired=method(&rt,"checkQrLogin",&[json!("qa-stale-key")]).await?;ensure!(expired["code"]==65,"stale QR not rejected: {expired}");
   let lyric=method(&rt,"getLyrics",&[search["items"][0].clone()]).await?;ensure!(lyric["lyrics"].as_str().unwrap_or("").contains("风从海面来"));
   ensure!(method(&rt,"fetchUserLibrary",&[]).await.is_err());let refused=method(&rt,"getPlaybackUrl",&[search["items"][0].clone()]).await.unwrap_err().to_string();ensure!(refused.contains("登录"),"{refused}");
   fs::write(out.join("provider.json"),serde_json::to_vec_pretty(&json!({"form":form,"anonymous":anonymous,"discover":discover,"staleQr":expired,"total":search["total"],"pages":[30,30,7],"last":list[66]["id"],"lyric":lyric,"denied":refused}))?)?;
   Ok::<_,anyhow::Error>(rt)
 })?;
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    let end = rt.clone();
    gpui_platform::application().run(move|cx|{
  gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());
  SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
  cx.spawn(async move|cx|{let value=async{
    let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.),px(0.)),size(px(1120.),px(680.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
    let hwnd=cx.update_window(h.into(),|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
    cx.background_executor().spawn(async move{super::settings_navigation_probe::size_hidden(hwnd,1120,680)}).await?;
    if qr_only {
        h.update(cx,|v,_,cx|v.show_accounts(Some("qishui".into()),false,cx))?;
        wait(h,cx,"consent",|v,cx|v.provider_accounts.read(cx).observed()["page"]=="notice").await?;
        click(h,"accounts-notice-accept",cx)?;
        wait(h,cx,"official QR response",|v,cx|matches!(v.provider_accounts.read(cx).observed()["page"].as_str(),Some("ready"|"error"))).await?;
        let response=h.update(cx,|v,_,cx|{let a=v.provider_accounts.read(cx);json!({"account":a.observed(),"displayError":a.fixture_display_error()})})?;
        snap(h,cx,&out,"official-qr")?;
        fs::write(out.join("qr.json"),serde_json::to_vec_pretty(&response)?)?;
        ensure!(response["account"]["page"]=="ready","official QR not issued: {}",response["displayError"]);
        return verify_phone(h,cx,&rt,&out,true).await
    }
    h.update(cx,|v,_,cx|{v.navigate_to_page("search",cx);v.start_search_page(false,cx);})?;
    wait(h,cx,"source",|v,_|v.search_sources.iter().any(|p|p.id=="qishui")).await?;
    h.update(cx,|v,_,cx|{v.handle_streaming_action(StreamingAction::SetSearchSource("qishui".into()),cx);v.handle_streaming_action(StreamingAction::SubmitSearch("月光".into()),cx);})?;
    wait(h,cx,"search",|v,_|{let s=v.shared.lock().unwrap();!s.streaming.search_loading && !s.streaming.search_tracks.is_empty()}).await?;
    snap(h,cx,&out,"anonymous-search")?;
    for (action,offset,n,first) in [
        (StreamingAction::LoadMoreSearch,30usize,30usize,"87400031"),
        (StreamingAction::LoadMoreSearch,60,7,"87400061"),
        (StreamingAction::PreviousSearchPage,30,30,"87400031"),
        (StreamingAction::PreviousSearchPage,0,30,"87400001")
    ] {
        h.update(cx,|v,_,cx|v.handle_streaming_action(action,cx))?;
        wait(h,cx,"search pagination",|v,_|{let g=v.shared.lock().unwrap();let m=&g.streaming;!m.search_loading && m.search_status.display_offset==offset && m.search_tracks.len()==n && m.search_tracks[0].id.contains(first)}).await?;
        if offset==60 { snap(h,cx,&out,"search-last-page")? }
    }
    h.update(cx,|v,_,cx|v.show_accounts(Some("qishui".into()),false,cx))?;
    wait(h,cx,"anonymous account consent",|v,cx|v.provider_accounts.read(cx).observed()["page"]=="notice").await?;
    snap(h,cx,&out,"consent")?;click(h,"accounts-notice-cancel",cx)?;
    wait(h,cx,"cancel leaves account unlinked",|v,cx|{let s=v.provider_accounts.read(cx).observed();s["page"]=="list" && s["connected"]==false}).await?;
    ensure!(rt.plugin_manager().settings_repository().get(ID,"auth")?.is_none(),"cancel stored credentials");
    h.update(cx,|v,_,cx|v.close_accounts(cx))?;frame(h,cx).await?;
    search_input::activate_song(h, 0, cx)?;
    wait(h,cx,"anonymous playback reject",|v,_|v.shared.lock().unwrap().streaming.search_status.action_error.as_ref().is_some_and(|s|s.contains("登录"))).await?;
    snap(h,cx,&out,"login-required")?;
    h.update(cx,|v,_,cx|v.show_accounts(Some("qishui".into()),false,cx))?;
    wait(h,cx,"account must ask for consent",|v,cx|v.provider_accounts.read(cx).observed()["page"]=="notice").await?;
    click(h,"accounts-notice-accept",cx)?;
    wait(h,cx,"issue official QR",|v,cx|v.provider_accounts.read(cx).observed()["page"]=="ready").await?;
    verify_phone(h,cx,&rt,&out,false).await?;
    h.update(cx,|v,_,cx|v.close_accounts(cx))?;frame(h,cx).await?;
    let proxy=rt.clone();let (login,library,protected,plain)=gpui_tokio::Tokio::spawn(cx,async move{
        let login=method(&proxy,"checkLogin",&[]).await?;ensure!(login["loggedIn"]==true && login["profile"]["nickname"]=="离线听众","{login}");
        let library=method(&proxy,"fetchUserLibrary",&[]).await?;ensure!(library["playlists"].as_array().is_some_and(|p|p.len()==2));
        let protected=method(&proxy,"getPlaybackUrl",&[json!({"id":"qishui:87400003"})]).await.unwrap_err().to_string();ensure!(protected.contains("未提供可直接播放"),"{protected}");
        let direct=method(&proxy,"getPlaybackUrl",&[json!({"id":"qishui:87400001"})]).await?;ensure!(direct.as_str().is_some_and(|s|s=="https://api.qishui.com/fixture-licensed/audio.wav"),"{direct}");
        Ok::<_,anyhow::Error>((login,library,protected,direct))
    }).await??;
    let pb=rt.app().playback();pb.set_volume(0.75)?;search_input::activate_song(h, 0, cx)?;
    let start=Instant::now();let mut samples=Vec::<f32>::new();let mut rate=0;
    loop{
       let native=pb.native().unwrap();ensure!(native.engine.playback_info()?.output_info.actual_backend=="bridge-pcm","unexpected physical output");
       if let Some(packet)=native.engine.pull_bridge_pcm_timeline(2048,2,16384)? {let channels=packet.pcm_info.channels as usize;rate=packet.pcm_info.sample_rate;if channels>0{samples.extend(packet.pcm_samples.iter().step_by(channels).copied());}}
       if samples.iter().filter(|v|v.abs()>0.02).count()>4096 {break}
       if start.elapsed()>Duration::from_secs(22){let diag=h.update(cx,|v,_,_|v.shared.lock().unwrap().streaming.search_status.action_error.clone())?;anyhow::bail!("no Bridge PCM: {diag:?}")}
       cx.background_executor().timer(Duration::from_millis(10)).await;
    }
    let active=samples.iter().position(|v|v.abs()>0.01).context("no audible samples")?;let rising=samples[active..].windows(2).enumerate().filter(|(_,w)|w[0]<=0. && w[1]>0.).map(|(i,_)|i).collect::<Vec<_>>();let freq=(rising.len()-1) as f64*rate as f64/(rising.last().unwrap()-rising.first().unwrap()) as f64;ensure!((freq-440.).abs()<3.,"PCM not test recording: {freq}");
    let window=pb.snapshot().window.context("no queue")?;let e=window.current.context("empty queue")?;ensure!(e.track_id.contains("87400001"),"wrong source selection {}",e.track_id);
    frame(h,cx).await?;snap(h,cx,&out,"playing-bridge")?;pb.pause()?;
    search_input::activate_song(h, 2, cx)?;
    wait(h,cx,"protected original package refusal",|v,_|v.shared.lock().unwrap().streaming.search_status.action_error.as_ref().is_some_and(|s|s.contains("未提供可直接播放"))).await?;
    let after=pb.snapshot().window.context("rejection cleared queue")?;
    ensure!(after.queue.id==window.queue.id && after.current.as_ref().map(|x|&x.entry_id)==Some(&e.entry_id),"rejected recording changed committed queue");
    snap(h,cx,&out,"protected-refused")?;
    h.update(cx,|v,_,cx|v.set_playing_page_open(true,cx))?;
    wait(h,cx,"original LRC attached to the active occurrence",|v,cx|{
      let lines=&v.playing_music.read(cx).model.lines;
      v.playing_lyrics.occurrence.as_deref()==Some(e.entry_id.as_str()) &&
        lines.iter().any(|l|l.text=="夜色轻轻落下") && lines.iter().any(|l|l.text=="风从海面来")
    }).await?;
    snap(h,cx,&out,"lyrics")?;
    h.update(cx,|v,_,cx|v.set_playing_page_open(false,cx))?;frame(h,cx).await?;
    h.update(cx,|v,_,cx|{v.handle_streaming_action(StreamingAction::SubmitSearch("离线故障".into()),cx)})?;
    wait(h,cx,"request failure",|v,_|{let s=v.shared.lock().unwrap(); !s.streaming.search_loading && (!s.streaming.search_status.warnings.is_empty()||s.streaming.search_error.is_some())}).await?;snap(h,cx,&out,"search-failure")?;
    h.update(cx,|v,_,cx|v.handle_streaming_action(StreamingAction::SubmitSearch("月光".into()),cx))?;
    wait(h,cx,"search recovery",|v,_|{let s=v.shared.lock().unwrap();!s.streaming.search_loading && !s.streaming.search_tracks.is_empty()}).await?;
    snap(h,cx,&out,"search-recovered")?;
    h.update(cx,|v,_,cx|v.show_accounts(Some("qishui".into()),false,cx))?;
    wait(h,cx,"authenticated profile",|v,cx|{let a=v.provider_accounts.read(cx).observed();a["provider"]=="qishui" && a["page"]=="profile" && a["connected"]==true}).await?;
    snap(h,cx,&out,"account")?;
    h.update(cx,|v,_,cx|v.close_accounts(cx))?;
    h.update(cx,|v,_,cx|{v.navigate_to_page("plugins",cx);v.handle_plugins_domain_event(super::plugins_controller::Event::HydratePlugins,cx);})?;
    let gear=format!("plug-set-{ID}");wait(h,cx,"settings",|_,cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key(&gear)).await?;click(h,&gear,cx)?;for _ in 0..6{frame(h,cx).await?}
    wait(h,cx,"original settings contribution",|_,cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("plug-panel-submit-0")).await?;
    click(h,"plug-panel-submit-0",cx)?;
    wait(h,cx,"settings form field",|_,cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("plug-set-field-state")).await?;
    snap(h,cx,&out,"settings")?;
    let proxy=rt.clone();let signed_out=gpui_tokio::Tokio::spawn(cx,async move{method(&proxy,"logout",&[]).await?;method(&proxy,"checkLogin",&[]).await}).await??;ensure!(signed_out["loggedIn"]==false);
    fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"login":login,"sessionSource":"original Passport QR: consent / scan / approve","library":library,"rejectedProtected":protected,"fixtureUrl":plain,"frequencyHz":freq,"sampleRateHz":rate,"activeLyrics":["夜色轻轻落下","风从海面来"],"sampleCount":samples.len(),"track":e.track_id,"queueId":window.queue.id,"protectedQueueUnchanged":after.current.map(|x|x.entry_id)==Some(e.entry_id),"cancelDidNotStoreCredentials":true,"uiPages":[30,30,7],"restored":true,"signedOut":signed_out,"output":"bridge-pcm"}))?)?;
    Ok::<_,anyhow::Error>(())}.await;*done.lock().unwrap()=Some(value);cx.update(|cx|cx.quit());}).detach();
 });
    exec.block_on(end.shutdown_async())?;
    result
        .lock()
        .unwrap()
        .take()
        .context("Qishui probe never finished")?
}

async fn verify_phone(
    h: H,
    cx: &mut AsyncApp,
    rt: &TwilightRuntime,
    out: &std::path::Path,
    exercise_recovery: bool,
) -> anyhow::Result<()> {
    async fn tick(h: H, cx: &mut AsyncApp, expect: &str) -> anyhow::Result<()> {
        h.update(cx, |v, _, cx| {
            v.provider_accounts.update(cx, |a, cx| a.fixture_tick(cx))
        })?;
        wait(h, cx, expect, |v, cx| {
            let a = v.provider_accounts.read(cx);
            a.observed()["page"] == expect && !a.fixture_poll_pending()
        })
        .await
    }
    let repo = rt.plugin_manager().settings_repository();
    tick(h, cx, "ready").await?;
    ensure!(repo.get(ID, "auth")?.is_none());
    if exercise_recovery {
        for (event, frame_name) in [("reject", "phone-refused"), ("expire", "qr-expired")] {
            rt.plugin_manager().fixture_qishui_phone(event)?;
            tick(h, cx, "expired").await?;
            ensure!(repo.get(ID, "auth")?.is_none());
            snap(h, cx, out, frame_name)?;
            click(h, "accounts-qr-refresh", cx)?;
            wait(h, cx, "regenerate", |v, cx| {
                v.provider_accounts.read(cx).observed()["page"] == "ready"
            })
            .await?;
        }
    }
    rt.plugin_manager().fixture_qishui_phone("scan")?;
    tick(h, cx, "scanned").await?;
    snap(h, cx, out, "scanned")?;
    ensure!(
        repo.get(ID, "auth")?.is_none(),
        "scan persisted identity without authorization"
    );
    rt.plugin_manager().fixture_qishui_phone("approve")?;
    tick(h, cx, "success").await?;
    snap(h, cx, out, "approved")?;
    let stored = repo
        .get(ID, "auth")?
        .context("original provider did not persist its authorization")?;
    ensure!(
        stored["profile"]["nickname"] == "离线听众"
            && stored["cookie"]
                .as_str()
                .is_some_and(|v| v.contains("sessionid=qishui-local-only")),
        "incorrect synthetic private session"
    );
    if !exercise_recovery {
        return Ok(());
    }
    h.update(cx, |v, _, cx| {
        v.close_accounts(cx);
        v.show_accounts(Some("qishui".into()), false, cx)
    })?;
    wait(h, cx, "reopened authenticated profile", |v, cx| {
        let a = v.provider_accounts.read(cx).observed();
        a["page"] == "profile" && a["connected"] == true
    })
    .await?;
    snap(h, cx, out, "profile")?;
    click(h, "accounts-logout", cx)?;
    wait(h, cx, "confirm logout", |v, cx| {
        v.provider_accounts.read(cx).observed()["confirmLogout"] == true
    })
    .await?;
    click(h, "accounts-logout", cx)?;
    wait(h, cx, "logout clears card", |v, cx| {
        let s = v.provider_accounts.read(cx).observed();
        s["connected"] == false && s["page"] != "profile"
    })
    .await?;
    ensure!(repo.get(ID, "auth")?.is_none(), "logout kept the session");
    fs::write(
        out.join("passport.json"),
        serde_json::to_vec_pretty(&json!({
            "version":"0.4.6","transport":"offline official Passport responses","states":["issued","waiting","rejected","refreshed","expired","refreshed","scanned","approved","profile","signed-out"],
            "persistedOnlyAfterApproval":true,"profile":"离线听众","privateSessionDeleted":true
        }))?,
    )?;
    Ok(())
}
