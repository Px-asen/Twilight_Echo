use super::super::drawer_motion_probe::{click, resize};
use super::*;
use gpui::AsyncApp;
use std::{fs, path::Path};
type H = WindowHandle<TwilightDesktopApp>;
pub(in crate::app_controller) fn seed(rt: &TwilightRuntime, root: &Path) -> anyhow::Result<()> {
    seed_selected(rt, root, None)
}
fn seed_selected(rt: &TwilightRuntime, root: &Path, only: Option<u32>) -> anyhow::Result<()> {
    use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
    let dir = root.join("media");
    fs::create_dir_all(&dir)?;
    let mut tracks = Vec::new();
    let encoded = include_bytes!("../../../scripts/fixtures/sdk-collection-cover.svg")
        .iter()
        .map(|b| format!("%{b:02x}"))
        .collect::<String>();
    let cover = format!("data:image/svg+xml,{encoded}");
    for n in 0..2 {
        let sec = 31 + n;
        let bytes = sec * 16000u32;
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        wav.resize(bytes as usize + 44, 0);
        for i in 0..27 {
            if only.is_some_and(|v| v != i) {
                continue;
            }
            let path = dir.join(format!("{i}-{n}.wav"));
            if !path.is_file() {
                fs::write(&path, &wav)?;
            }
            tracks.push(TrackInput {
                id: format!("wave-{i}-{n}"),
                source: "local".into(),
                title: format!("Tide {:02} / {}", i + 1, n + 1),
                artist: "Mira Chen".into(),
                album_artist: "Mira Chen".into(),
                album: format!("Harbor {:02}", i + 1),
                track_number: Some((n + 1) as i64),
                file_path: path.display().to_string(),
                duration: sec as f64,
                cover_ref: (i == 0).then(|| cover.clone()),
                codec: "WAV".into(),
                is_lossless: true,
                ..Default::default()
            });
        }
    }
    upsert_tracks(rt.app().db(), &tracks)?;
    Ok(())
}
fn setup(out: &Path, mode: &str) -> anyhow::Result<Arc<TwilightRuntime>> {
    let profile = out.join("profile");
    fs::create_dir_all(&profile)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
    }
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
    let empty = out.join("bundled");
    fs::create_dir_all(&empty)?;
    cfg.bundled_plugins_dir = Some(empty);
    let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/examples/full-interface");
    let src = if matches!(
        mode,
        "sdk-collection" | "sdk-collection-controls" | "sdk-collection-error"
    ) {
        original
    } else {
        let path = out.join("variant");
        fs::create_dir_all(path.join("ui"))?;
        for name in ["index.html", "app.js", "bridge.js", "app.css"] {
            fs::copy(original.join("ui").join(name), path.join("ui").join(name))?;
        }
        let mut m: Value = serde_json::from_slice(&fs::read(original.join("plugin.json"))?)?;
        if mode == "sdk-collection-restricted" {
            m["permissions"]
                .as_array_mut()
                .unwrap()
                .retain(|p| p != "player:control");
        } else {
            let css = path.join("ui/app.css");
            fs::write(&css, fs::read_to_string(&css)? + "\nh1 { color: red; }")?;
        }
        fs::write(path.join("plugin.json"), serde_json::to_vec_pretty(&m)?)?;
        path
    };
    let rt = TwilightRuntime::new(cfg)?;
    rt.app().update_settings(|s| {
        s.developer_mode = true;
        s.onboarding_completed = true;
        s.watch_library = false;
    })?;
    if mode == "sdk-collection" {
        rt.app().playback().set_volume(0.7)?;
    }
    tokio::runtime::Runtime::new()?.block_on(async {
        if !matches!(mode,"sdk-collection-controls"|"sdk-collection-error") {rt.plugin_manager().install_dev_directory(&src,true).await?;}
        rt.plugin_manager().discover_plugins().await?;
        let opened=rt.open_plugin_experience_selected(ID,Some("main")).await?;
        anyhow::ensure!(matches!(opened,twilight_core::hub::hub_plugins::OpenedPluginExperience::HtmlBridge{native_sdk_collection,..} if native_sdk_collection==(mode!="sdk-collection-modified")),"package identity mismatch: {opened:?}");
        Ok::<_, anyhow::Error>(())
    })?;
    Ok(rt)
}
async fn wait(
    h: H,
    cx: &mut AsyncApp,
    why: &str,
    pred: impl Fn(&TwilightDesktopApp, &App) -> bool,
) -> anyhow::Result<()> {
    for _ in 0..140 {
        if h.update(cx, |a, _, cx| pred(a, cx))? {
            cx.update_window(h.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })?;
            return Ok(());
        }
        cx.background_executor()
            .timer(Duration::from_millis(45))
            .await;
    }
    let reason = h.update(cx, |a, _, cx| {
        a.sdk_collection.as_ref().map(|v| {
            let v = v.read(cx);
            format!("{} | {} | {:?} | {}", v.status, v.error, v.player, v.detail)
        })
    })?;
    anyhow::bail!("{why}: {reason:?}")
}
fn shot(h: H, cx: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    eprintln!("sdk capture: {name}");
    cx.update_window(h.into(), |_, w, cx| {
        anyhow::ensure!(
            w.is_visible()
                && unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                    != crate::capture::extract_window_hwnd(w).unwrap()
        );
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn top(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |a, _, cx| {
        a.sdk_collection
            .as_ref()
            .unwrap()
            .read(cx)
            .scroll
            .set_offset(point(px(0.), px(0.)));
    })?;
    cx.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(())
}
fn bottom(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |a, _, cx| {
        a.sdk_collection
            .as_ref()
            .unwrap()
            .read(cx)
            .scroll
            .scroll_to_bottom();
    })?;
    cx.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(())
}
async fn compact(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (raw, k) = cx.update_window(h.into(), |_, w, _| {
        (
            crate::capture::extract_window_hwnd(w).unwrap().0 as usize,
            w.scale_factor(),
        )
    })?;
    let (mut x, mut y) = ((560. * k) as i32, (720. * k) as i32);
    for _ in 0..3 {
        cx.background_executor()
            .spawn(async move { super::super::settings_navigation_probe::size_hidden(raw, x, y) })
            .await?;
        cx.background_executor()
            .timer(Duration::from_millis(90))
            .await;
        let z = cx.update_window(h.into(), |_, w, cx| {
            w.bounds_changed(cx);
            w.viewport_size()
        })?;
        let (dx, dy) = (560. - z.width.as_f32(), 720. - z.height.as_f32());
        if dx.abs() < 1. && dy.abs() < 1. {
            return Ok(());
        }
        x += (dx * k) as i32;
        y += (dy * k) as i32;
    }
    anyhow::bail!("compact viewport")
}
fn open(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |a, _, cx| {
        a.handle_plugin_action(
            twilight_shell::hub_pages::PluginAction::OpenPluginExperience(ID.into()),
            cx,
        )
    })?;
    Ok(())
}
async fn stale_album(
    h: H,
    cx: &mut AsyncApp,
    rt: &TwilightRuntime,
    out: &Path,
) -> anyhow::Result<()> {
    wait(h, cx, "stored album grid", |a, cx| {
        a.sdk_collection.as_ref().is_some_and(|e| {
            let v = e.read(cx);
            v.ready
                && v.night
                && v.total == 27
                && v.albums.get(1).is_some_and(|p| p["title"] == "Harbor 02")
        })
    })
    .await?;
    top(h, cx)?;
    let stale = h.update(cx, |a, _, cx| {
        a.sdk_collection.as_ref().unwrap().read(cx).albums[1]["id"].clone()
    })?;
    let targets = ["wave-1-0".to_string(), "wave-1-1".to_string()];
    let removed = twilight_core::twilight_db::library::remove_tracks(rt.app().db(), &targets)?;
    let result=async{
        anyhow::ensure!(removed==2,"expected two deleted fixture rows, got {removed}");
        wait(h,cx,"library change retains shown card",|a,cx|a.sdk_collection.as_ref().is_some_and(|e|e.read(cx).status.contains("曲库已更新"))).await?;
        click(h,"sdk-album-1",cx)?;
        wait(h,cx,"removed album reports error",|a,cx|a.sdk_collection.as_ref().is_some_and(|e|!e.read(cx).error.is_empty())).await?;
        let (error,old)=h.update(cx,|a,_,cx|{let v=a.sdk_collection.as_ref().unwrap().read(cx);(v.error.clone(),v.queue.len())})?;
        rt.app().playback().enqueue_items(&[twilight_core::twilight_db::queue::QueueInsertItem{track_id:"wave-2-0".into(),snapshot_json:None}],false)?;
        wait(h,cx,"unrelated updated queue",|a,cx|a.sdk_collection.as_ref().is_some_and(|e|e.read(cx).queue.len()==old+1)).await?;
        let (after,id)=h.update(cx,|a,_,cx|{let v=a.sdk_collection.as_ref().unwrap().read(cx);(v.error.clone(),v.queue.last().and_then(|t|t["queueEntryId"].as_str()).unwrap_or("").to_owned())})?;
        rt.app().playback().remove_queue_entry(&id)?;
        anyhow::ensure!(after==error,"queue notification cleared catalog error");
        shot(h,cx,out,"error")?;
        click(h,"sdk-refresh",cx)?;wait(h,cx,"refresh removes old card",|a,cx|a.sdk_collection.as_ref().is_some_and(|e|{let v=e.read(cx);v.total==26&&v.error.is_empty()&&v.albums.iter().all(|p|p["id"]!=stale)})).await?;
        shot(h,cx,out,"error-recovered")?;
        Ok::<_,anyhow::Error>(json!({"stale":"Harbor 02","message":error,"removedTracks":removed,"queueBefore":old,"queueDuring":old+1,"survivedQueueSync":true,"refreshedAlbums":26}))
    }.await;
    seed_selected(rt, out, Some(1))?;
    let receipt = result?;
    fs::write(
        out.join("error-result.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    Ok(())
}
pub fn run(out: PathBuf, mode: &str) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let rt = setup(&out, mode)?;
    if mode == "sdk-collection-modified" {
        fs::write(out.join("result.json"), br#"{"nativeReplacement":false}"#)?;
        return Ok(());
    }
    let restricted = mode == "sdk-collection-restricted";
    let continuing = mode == "sdk-collection-controls";
    let errors_only = mode == "sdk-collection-error";
    let result = Arc::new(Mutex::new(None));
    let ret = result.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
 cx.spawn(async move|cx|{let work=async{
 let h=cx.update(|cx|{let mut o=main_window_options(cx);
 // Simulate a narrow work area for the SDK document's phone-width media query.
 o.window_min_size=Some(size(px(320.),px(490.)));o.focus=false;o.show=false;cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;h.update(cx,|_,w,_|crate::capture::present_motion_fixture(w,1040.,720.))??;cx.background_executor().timer(Duration::from_millis(140)).await;resize(h,cx).await?;
 open(h,cx)?;
 if errors_only{stale_album(h,cx,&rt,&out).await?;return Ok(());}
 if restricted{
     wait(h,cx,"missing permission",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|!v.read(cx).ready&&v.read(cx).error.contains("player.play"))).await?;
     shot(h,cx,&out,"restricted")?;click(h,"rhine-host-back",cx)?;wait(h,cx,"caption exit",|a,_|a.sdk_collection.is_none()).await?;
     fs::write(out.join("result.json"),br#"{"controlsDisabled":true,"windowBack":true}"#)?;return Ok(());
 }
 if continuing {wait(h,cx,"cold reopen",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).ready&&v.read(cx).night&&v.read(cx).total==27)).await?;}else{
 wait(h,cx,"empty",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).status.starts_with("曲库为空"))).await?;shot(h,cx,&out,"00-empty")?;
 seed(&rt,&out)?;wait(h,cx,"invalidation",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).status.contains("曲库已更新"))).await?;
 click(h,"sdk-refresh",cx)?;wait(h,cx,"first 24",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).albums.len()==24)).await?;shot(h,cx,&out,"01-library")?;
 bottom(h,cx)?;click(h,"sdk-more",cx)?;wait(h,cx,"more",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).albums.len()==27&&!v.read(cx).more)).await?;
 top(h,cx)?;click(h,"sdk-album-0",cx)?;wait(h,cx,"detail",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).detail.contains("2 首"))).await?;cx.background_executor().timer(Duration::from_millis(150)).await;shot(h,cx,&out,"02-detail")?;
 }
 // A cold reopen with the first populated library can legitimately have the host's
 // metadata-consent dialog above the entire experience. Use its real opt-out button.
 if h.update(cx,|a,_,cx|a.dialogs_host.read(cx).model.metadata_consent.visible)?{
    wait(h,cx,"consent control",|a,cx|a.dialogs_host.read(cx).model.metadata_consent.visible && cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("consent-decline")).await?;
    click(h,"consent-decline",cx)?;
    wait(h,cx,"host consent dismissed",|a,cx|!a.dialogs_host.read(cx).model.metadata_consent.visible).await?;
 }
 top(h,cx)?;click(h,"sdk-query",cx)?;cx.update_window(h.into(),|_,w,cx|{w.refresh();w.draw(cx).clear(cx);})?;anyhow::ensure!(cx.update_window(h.into(),|_,w,cx|twilight_ui::settings_text_input::is_editing(w,cx))?,"query did not receive focus");cx.update_window(h.into(),|_,w,cx|{for ch in "Tide 01".chars(){let key=if ch==' '{"space".into()}else{ch.to_ascii_lowercase().to_string()};w.dispatch_keystroke(gpui::Keystroke{key,key_char:Some(ch.to_string()),modifiers:Default::default()},cx);}})?;
 let typed=h.update(cx,|a,_,cx|a.sdk_collection.as_ref().unwrap().read(cx).query.clone())?;anyhow::ensure!(typed=="Tide 01","native IME draft: {typed:?}"); click(h,"sdk-search",cx)?;wait(h,cx,"search",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).detail=="歌曲搜索结果"&&v.read(cx).tracks.len()==2)).await?;if !continuing{shot(h,cx,&out,"03-search")?;}
 click(h,"sdk-track-0",cx)?;wait(h,cx,"play search",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).queue.len()==2&&v.read(cx).player["currentTrack"]["id"]=="wave-0-0")).await?;if !continuing{shot(h,cx,&out,"04-queue")?;}
 if !continuing{ click(h,"sdk-theme",cx)?;wait(h,cx,"night",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).night)).await?;shot(h,cx,&out,"05-night")?;}compact(h,cx).await?;shot(h,cx,&out,"06-compact")?;resize(h,cx).await?;
 click(h,"sdk-queue-1",cx)?;wait(h,cx,"queue occurrence",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).player["currentTrack"]["id"]=="wave-0-1")).await?;
 click(h,"sdk-previous",cx)?;wait(h,cx,"previous",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).player["currentTrack"]["id"]=="wave-0-0")).await?;
 click(h,"sdk-next",cx)?;wait(h,cx,"next",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).player["currentTrack"]["id"]=="wave-0-1")).await?;
 click(h,"sdk-toggle",cx)?;wait(h,cx,"pause",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).player["playing"]==false)).await?;
 click(h,"sdk-seek-range",cx)?;wait(h,cx,"seek",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).player["currentTime"].as_f64().is_some_and(|s|s>9.&&s<23.))).await?;
 click(h,"sdk-volume-range",cx)?;wait(h,cx,"volume",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).player["volume"].as_f64().is_some_and(|s|(s-0.5).abs()<0.06))).await?;
 click(h,"sdk-settings",cx)?;wait(h,cx,"settings",|a,_|a.shared.lock().is_ok_and(|s|s.active_tool==Some(TitleBarTool::Settings))).await?;shot(h,cx,&out,"host-settings")?;
 click(h,"rhine-console-close",cx)?;wait(h,cx,"settings closed",|a,_|a.shared.lock().is_ok_and(|s|s.active_tool.is_none())).await?;top(h,cx)?;click(h,"sdk-exit",cx)?;wait(h,cx,"exit",|a,_|a.sdk_collection.is_none()).await?;
 open(h,cx)?;wait(h,cx,"persistent tone",|a,cx|a.sdk_collection.as_ref().is_some_and(|v|v.read(cx).ready&&v.read(cx).night)).await?;
 stale_album(h,cx,&rt,&out).await?;

 fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"installed":ID,"bridge":2,"coldReopen":continuing,"viewport":560,"seekAndVolume":true,"previousAndNext":true,"toggle":true,"empty":true,"pagination":[24,27],"searchTracks":2,"queueOccurrence":"wave-0-1","privateTone":"night","hostPanel":true,"reopened":true,"error":true}))?)?;Ok::<_,anyhow::Error>(())
 }.await;*result.lock().unwrap()=Some(work);cx.update(|cx|cx.quit())}).detach();});
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no result"))?
}

#[path="sdk_battery_probe.rs"] pub mod battery;
