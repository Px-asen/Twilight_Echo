//! Real host services through the installed Rhine workspace, without foreground or speaker output.
use super::lyrics_settings_probe::{click, frame, hidden, key};
use super::*;
use gpui::AsyncApp;
use serde_json::{Value, json};
use std::io::Write;
use twilight_core::hub::rhine::PLUGIN_ID;
use twilight_pages::rhine::WorkspacePage;
type H = WindowHandle<TwilightDesktopApp>;
const PROVIDER_PLUGIN: &str = "com.example.rhine-services-fixture";

fn resize(raw: usize) -> anyhow::Result<()> {
    use windows::Win32::{
        Foundation::{HWND, RECT},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    };
    let hwnd = HWND(raw as *mut _);
    let (mut client, mut outer) = (RECT::default(), RECT::default());
    unsafe {
        let previous = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd));
        let r = (|| {
            GetClientRect(hwnd, &mut client)?;
            GetWindowRect(hwnd, &mut outer)?;
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                1440 + outer.right - outer.left - client.right + client.left,
                960 + outer.bottom - outer.top - client.bottom + client.top,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
            )?;
            Ok::<_, anyhow::Error>(())
        })();
        SetThreadDpiAwarenessContext(previous);
        r
    }
}
fn snapshot(h: H, out: &std::path::Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.simulate_next_frame(cx);
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    h.update(cx,|app,w,cx|{
        hidden(w)?;
        let v=app.rhine.view.as_ref().map(|v|v.read(cx));
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({"hidden":true,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"page":v.map(|v|format!("{:?}",v.workspace)),"results":v.map(|v|&v.host_results),"errors":v.map(|v|&v.host_errors),"audit":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
async fn wait(
    h: H,
    cx: &mut AsyncApp,
    check: impl Fn(&TwilightDesktopApp, &App) -> bool,
) -> anyhow::Result<()> {
    for _ in 0..80 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| check(app, cx))? {
            return Ok(());
        }
    }
    let error = h.update(cx, |a, _, cx| {
        a.rhine
            .view
            .as_ref()
            .map(|v| format!("{:?}", v.read(cx).host_errors))
    })?;
    anyhow::bail!("service did not settle: {error:?}")
}
async fn navigate(h: H, page: WorkspacePage, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let open = h.update(cx, |a, _, cx| {
        a.rhine.view.as_ref().unwrap().read(cx).workspace.is_some()
    })?;
    if open {
        reach(h, &format!("rhine-workspace-{page:?}"), cx).await?;
    } else {
        h.update(cx, |a, _, cx| {
            a.rhine
                .view
                .as_ref()
                .unwrap()
                .update(cx, |v, cx| v.show_workspace(page, cx))
        })?;
    }
    let method = page.read_method();
    wait(h, cx, |a, cx| {
        a.rhine
            .view
            .as_ref()
            .is_some_and(|v| method.is_none_or(|m| v.read(cx).host_results.contains_key(m)))
    })
    .await
}
async fn reach(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..32 {
        frame(h, cx).await?;
        let ready = cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let b = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|a| a.first())
                .copied();
            let Some(b) = b else {
                return Ok::<_, anyhow::Error>(false);
            };
            let middle = b[1] + b[3] / 2.;
            let top = if id.starts_with("rhine-workspace-") {
                60.
            } else {
                225.
            };
            if middle > top && middle < 900. {
                return Ok(true);
            }
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(1000.), px(600.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                        px(0.),
                        px(if middle < top { 240. } else { -240. }),
                    )),
                    ..Default::default()
                }),
                cx,
            );
            Ok(false)
        })??;
        if ready {
            return click(h, id, cx);
        }
    }
    anyhow::bail!("control not reachable: {id}")
}
async fn input(h: H, id: &str, text: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    reach(h, id, cx).await?;
    frame(h, cx).await?;
    key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_keystroke(
            gpui::Keystroke {
                modifiers: Default::default(),
                key: "text".into(),
                key_char: Some(text.into()),
            },
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    key(h, "tab", cx)?;
    frame(h, cx).await
}
async fn request(h: H, method: &str, args: Value, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let (rt, state, queue, q) = h.update(cx, |a, _, _| {
        (
            a.runtime.as_ref().unwrap().clone(),
            a.rhine.services.clone(),
            a.rhine.queue.clone(),
            a.event_queue.clone(),
        )
    })?;
    let method = method.to_owned();
    let receipt = Arc::new(parking_lot::Mutex::new(None));
    let output = receipt.clone();
    cx.update(|cx| {
        gpui_tokio::Tokio::spawn(cx, async move {
            *output.lock() =
                Some(rhine_controller::request(&rt, state, queue, &method, args, &q).await);
        })
    })
    .detach();
    for _ in 0..100 {
        frame(h, cx).await?;
        if let Some(result) = receipt.lock().take() {
            return result.map_err(anyhow::Error::msg);
        }
    }
    anyhow::bail!("host request timeout")
}
fn initialize(
    profile: &std::path::Path,
    package: &std::path::Path,
    io: &tokio::runtime::Runtime,
) -> anyhow::Result<Arc<TwilightRuntime>> {
    let bytes = 48_000u32 * 2 * 2 * 20;
    let mut wav = b"RIFF".to_vec();
    wav.extend((bytes + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(192_000u32.to_le_bytes());
    wav.extend(4u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    wav.resize(44 + bytes as usize, 0);
    fs::create_dir_all(profile.join("music"))?;
    let path = profile.join("music/fixture.wav");
    fs::write(&path, wav)?;
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(profile, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.offline_bilibili_fixture = true;
    cfg.bundled_plugins_dir = Some(profile.join("no-bundled"));
    let rt = TwilightRuntime::new(cfg)?;
    io.block_on(rt.choose_metadata_setup(false))?;
    rt.app().update_settings(|s| {
        s.theme = ThemeMode::Light;
        s.onboarding_completed = true;
        s.window_transparency = false;
        s.watch_library = false;
        s.online_lyrics_fallback = false;
        s.smtc_enabled = false;
        s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
        s.software_volume = 0.;
        s.startup_experience = Some(twilight_core::settings::StartupExperienceSelection {
            plugin_id: PLUGIN_ID.into(),
            experience_id: twilight_core::hub::rhine::EXPERIENCE_ID.into(),
        });
    })?;
    twilight_core::twilight_db::library::upsert_tracks(
        rt.app().db(),
        &[twilight_core::twilight_db::library::TrackInput {
            id: "local-fixture".into(),
            title: "Daybreak".into(),
            artist: "Twilight Ensemble".into(),
            album: "Native Services".into(),
            duration: 20.,
            file_path: path.to_string_lossy().into(),
            source: "local".into(),
            codec: "WAV".into(),
            ..Default::default()
        }],
    )?;
    let engine = Arc::new(twilight_core::tae::Engine::new()?);
    rt.app().attach_native_engine(engine.clone())?;
    let config = twilight_core::tae::OutputConfig {
        output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    engine.set_output_backend(&config.output)?;
    engine.set_output_device(&config.device_id)?;
    engine.set_output_config(&config)?;
    rt.app().playback().apply_output_config(config)?;
    io.block_on(rt.plugin_manager().install_dev_directory(package, true))?;
    let fixture = profile.join("provider-fixture");
    fs::create_dir(&fixture)?;
    fs::write(fixture.join("plugin.json"),json!({"id":PROVIDER_PLUGIN,"name":"Rhine Services Fixture","version":"1.0.0","description":"Isolated contract fixture","author":"Test","license":"MIT","type":["provider"],"main":"index.js","apiVersion":4,"engines":{"twilightEcho":">=0.20.0"},"permissions":["network","library:read"]}).to_string())?;
    let source = r#"module.exports={async activate(ctx){await ctx.twilight.mediaProviders.register({id:'fixture',name:'Fixture source',capabilities:['search','playbackUrl','playlist','login'],ui:{authType:'qr'},async checkLogin(){return {loggedIn:true,profile:{nickname:'Fixture listener'}}},async logout(){},async getPlaybackUrl(){return {url:__URL__,referer:"https://www.kugou.com/"}},async searchSongs(){return {total:1,items:[{id:'fixture:1',title:'Cloud Daybreak',artist:'Test Artist',album:'Remote Album',duration:1,format:'wav',source:'fixture'}]}},async fetchPlaylistTracksPage(){return {total:1,nextOffset:null,hasMore:false,tracks:[{id:'fixture:1',title:'Cloud Daybreak',artist:'Test Artist',album:'Remote Album',duration:1,format:'wav',source:'fixture'}]}},async fetchUserLibrary(){return {likedPlaylist:null,playlists:[{id:'library-one',name:'Fixture collection',trackCount:1}]}},async fetchRecommendSongs(){return [{id:'fixture:1',title:'Cloud Daybreak',artist:'Test Artist',album:'Remote Album',duration:1,format:'wav',source:'fixture'}]}})}}"#;
    fs::write(
        fixture.join("index.js"),
        source.replace(
            "__URL__",
            &serde_json::to_string("https://fixture.kugou.com/fixture.wav")?,
        ),
    )?;
    io.block_on(rt.plugin_manager().install_dev_directory(&fixture, true))?;
    io.block_on(rt.plugin_manager().ensure_plugin_active(PROVIDER_PLUGIN))?;
    let providers = io.block_on(rt.list_providers());
    fs::write(
        profile.join("provider-registration.json"),
        serde_json::to_vec_pretty(&providers)?,
    )?;
    if !providers.iter().any(|p| p.id == "fixture") {
        io.block_on(rt.shutdown_async())?;
        anyhow::bail!("fixture provider did not register");
    }
    let desc = io.block_on(
        rt.authorize_rhine(twilight_core::twilight_plugins::TwilightPluginPermission::Settings),
    )?;
    fs::create_dir_all(&desc.paths.data_dir)?;
    fs::write(desc.paths.data_dir.join("experience-preferences.json"),json!({"localPreferences":{"rhine-music-preferences":json!({"reduced":true,"useDefaultCovers":true,"sound":false,"bgm":false}).to_string()}}).to_string())?;
    rt.app()
        .playback()
        .set_play_mode(twilight_core::PlaybackOrderMode::Repeat)?;
    Ok(rt)
}
pub fn run(package: PathBuf, out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir(&out)?;
    let profile = out.join("profile");
    fs::create_dir(&profile)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        std::env::set_var("TWILIGHT_GPUI_RHINE_AUDIO_PROBE", "1");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = initialize(&profile, &package, &io)?;
    let shutdown = rt.clone();
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move|cx|{let outcome=async{
            let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.),px(0.)),size(px(1440.),px(960.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
            let hwnd=cx.update_window(h.into(),|_,w,_|crate::capture::extract_window_hwnd(w).unwrap().0 as usize)?;resize(hwnd)?;cx.update_window(h.into(),|_,w,cx|w.bounds_changed(cx))?;
            wait(h,cx,|a,cx|a.rhine.view.as_ref().is_some_and(|v|v.read(cx).ready)).await?;
            let host_events=out.join("host-requests.jsonl");
            let _host_receipts=h.update(cx,|a,_,cx|{
                cx.subscribe(a.rhine.view.as_ref().unwrap(),move|_,_,event:&twilight_pages::rhine::RhineAction,_|{
                    if let twilight_pages::rhine::RhineAction::Host{method,params,request}=event {
                        let mut f=fs::OpenOptions::new().create(true).append(true).open(&host_events).unwrap();
                        writeln!(f,"{}",json!({"method":method,"params":params,"request":request})).unwrap();
                    }
                })
            })?;
            navigate(h,WorkspacePage::Radio,cx).await?;snapshot(h,&out,"00-radio-empty",cx)?;
            input(h,"rhine-input-radio-name","Night Signal",cx).await?;input(h,"rhine-input-radio-url","https://example.org/stream.flac",cx).await?;reach(h,"rhine-radio-add",cx).await?;
            wait(h,cx,|a,cx|a.rhine.view.as_ref().unwrap().read(cx).host_results.get("radio.list").and_then(Value::as_array).is_some_and(|a|a.len()==1)).await?;
            snapshot(h,&out,"01-radio-created",cx)?;
            reach(h,"rhine-service-0-radio.remove",cx).await?;wait(h,cx,|a,cx|a.rhine.view.as_ref().unwrap().read(cx).host_results.get("radio.list").and_then(Value::as_array).is_some_and(Vec::is_empty)).await?;
            navigate(h,WorkspacePage::Playlists,cx).await?;input(h,"rhine-input-playlist-name","Rhine Saved Sources",cx).await?;reach(h,"rhine-playlist-create",cx).await?;
            wait(h,cx,|a,cx|a.rhine.view.as_ref().unwrap().read(cx).host_results.get("library.playlists").and_then(Value::as_array).is_some_and(|rows|rows.iter().any(|p|p["name"]=="Rhine Saved Sources"))).await?;
            let playlists=request(h,"library.playlists",json!({}),cx).await?;let playlist=playlists.as_array().unwrap().iter().find(|p|p["name"]=="Rhine Saved Sources").unwrap()["id"].clone();
            navigate(h,WorkspacePage::Online,cx).await?;
            snapshot(h,&out,"02a-online-ready",cx)?;
            input(h,"rhine-input-online-query","Daybreak",cx).await?;reach(h,"rhine-online-search",cx).await?;
            snapshot(h,&out,"02b-online-request",cx)?;
            wait(h,cx,|a,cx|a.rhine.view.as_ref().unwrap().read(cx).host_results.contains_key("online.search")).await?;
            reach(h,"rhine-result-online.search-0",cx).await?;wait(h,cx,|a,_|a.runtime.as_ref().unwrap().app().playback().snapshot().clock.state==twilight_core::PlaybackTransportState::Playing).await?;
            request(h,"player.pause",json!({}),cx).await?;
            let remote_queue=request(h,"player.queue",json!({}),cx).await?;
            anyhow::ensure!(remote_queue.as_array().is_some_and(|rows|rows.iter().any(|track|track["id"]=="fixture:1"&&track["title"]=="Cloud Daybreak"&&track["queueEntryId"].as_str().is_some_and(|id|!id.is_empty()))),"saved remote track is absent from player.queue: {remote_queue}");
            anyhow::ensure!(request(h,"player.play",json!({"id":"fixture:1","ids":"fixture:1"}),cx).await.is_err());
            anyhow::ensure!(request(h,"player.play",json!({"id":"fixture:missing","ids":["fixture:1"]}),cx).await.is_err());
            anyhow::ensure!(request(h,"player.queue",json!({}),cx).await?==remote_queue,"rejected remote play mutated the queue");
            request(h,"library.addToPlaylist",json!({"playlistId":playlist,"id":"fixture:1"}),cx).await?;
            let favorite=request(h,"library.favorite",json!({"id":"fixture:1"}),cx).await?;anyhow::ensure!(favorite["favorite"]==true);
            navigate(h,WorkspacePage::Playlists,cx).await?;snapshot(h,&out,"02-remote-playlist",cx)?;
            navigate(h,WorkspacePage::Themes,cx).await?;reach(h,"rhine-theme-create",cx).await?;
            wait(h,cx,|a,cx|a.rhine.view.as_ref().unwrap().read(cx).host_results.get("themes.list").and_then(|v|v["projects"].as_array()).is_some_and(|a|!a.is_empty())).await?;
            let themes=request(h,"themes.list",json!({}),cx).await?;let project=&themes["projects"][0];
            reach(h,"rhine-service-0-themes.read",cx).await?;wait(h,cx,|a,cx|a.rhine.view.as_ref().unwrap().read(cx).host_results.contains_key("themes.read")).await?;
            let read=request(h,"themes.read",json!({"id":project["id"]}),cx).await?;
            let control=read["controls"].as_array().unwrap().iter().find(|c|c["type"]=="color").unwrap();
            let control_id=control["id"].as_str().unwrap();input(h,&format!("rhine-input-theme-value-{control_id}"),"#244a62",cx).await?;reach(h,&format!("rhine-theme-save-{control_id}"),cx).await?;
            wait(h,cx,|a,cx|a.rhine.view.as_ref().unwrap().read(cx).host_results.get("themes.edit").is_some_and(|v|v["revision"].as_u64()>read["revision"].as_u64())).await?;
            let edited=request(h,"themes.read",json!({"id":read["id"]}),cx).await?;
            anyhow::ensure!(request(h,"themes.edit",json!({"id":read["id"],"revision":read["revision"],"tone":"pureWhite","control":control["id"],"value":"#ff0000"}),cx).await.is_err());
            reach(h,"rhine-workspace-reload",cx).await?;frame(h,cx).await?;reach(h,"rhine-service-0-themes.apply",cx).await?;
            wait(h,cx,|a,_|a.appearance_domain.applied_workshop.as_ref().is_some_and(|p|p.id==read["id"].as_str().unwrap())).await?;snapshot(h,&out,"03-theme-applied",cx)?;
            let persisted=appearance_controller::load_workshop_projects(&rt.app().paths().data_dir).1.unwrap();anyhow::ensure!(persisted.revision>edited["revision"].as_u64().unwrap());anyhow::ensure!(persisted.values.pure_white.get(control["id"].as_str().unwrap()).is_some_and(|v|v=="#244a62"));
            navigate(h,WorkspacePage::Dsp,cx).await?;reach(h,"rhine-dsp-create",cx).await?;
            wait(h,cx,|a,_|!a.runtime.as_ref().unwrap().app().settings().snapshot().dsp_scenes.is_empty()).await?;
            reach(h,"rhine-workspace-reload",cx).await?;frame(h,cx).await?;reach(h,"rhine-service-0-dsp.apply",cx).await?;
            let scenes=rt.app().settings().snapshot().dsp_scenes;let scene=scenes.first().unwrap().id.clone();wait(h,cx,|a,_|a.runtime.as_ref().unwrap().app().playback().native().unwrap().dsp.rack_state().scene_id.as_deref()==Some(scene.as_str())).await?;
            let catalog=request(h,"dsp.read",json!({}),cx).await?;let catalog_index=catalog["catalog"].as_array().unwrap().iter().position(|n|n["type"]=="crossfeed").unwrap();
            reach(h,&format!("rhine-dsp-0-add-{catalog_index}"),cx).await?;wait(h,cx,|a,_|a.runtime.as_ref().unwrap().app().playback().native().unwrap().dsp.rack_state().graph.nodes.iter().any(|n|n.node_type==twilight_core::tae::DspNodeType::Crossfeed)).await?;
            let state=request(h,"dsp.read",json!({}),cx).await?;let node=state["state"]["graph"]["nodes"].as_array().unwrap().iter().find(|n|n["type"]=="crossfeed").unwrap()["id"].clone();
            request(h,"dsp.node",json!({"sceneId":scene,"nodeId":node,"action":"update","params":{"strength":0.42}}),cx).await?;
            let native=rt.app().playback().native().unwrap();let(rack,ack)=native.dsp.confirmed_rack()?;anyhow::ensure!(ack.active_scene_id.as_deref()==Some(scene.as_str()));anyhow::ensure!(rack.graph.nodes.iter().any(|n|n.params.get("strength")==Some(&json!(0.42))));
            reach(h,"rhine-workspace-reload",cx).await?;frame(h,cx).await?;snapshot(h,&out,"04-dsp-acknowledged",cx)?;
            navigate(h,WorkspacePage::Diagnostics,cx).await?;input(h,"rhine-input-diagnostic-note","Rhine host services acceptance",cx).await?;reach(h,"rhine-diagnostic-mark",cx).await?;
            wait(h,cx,|a,_|a.runtime.as_ref().unwrap().app().paths().data_dir.join("logs/problem-markers.log").is_file()).await?;snapshot(h,&out,"05-diagnostics-marker",cx)?;
            request(h,"plugins.disable",json!({"id":PROVIDER_PLUGIN}),cx).await?;
            anyhow::ensure!(request(h,"player.play",json!({"id":"fixture:1"}),cx).await.is_err());
            request(h,"plugins.enable",json!({"id":PROVIDER_PLUGIN}),cx).await?;
            let persisted_playlists=request(h,"library.playlists",json!({}),cx).await?;anyhow::ensure!(persisted_playlists.as_array().unwrap().iter().any(|p|p["id"]==playlist&&p["tracks"][0]["title"]=="Cloud Daybreak"));
            request(h,"player.play",json!({"id":"fixture:1"}),cx).await?;request(h,"player.pause",json!({}),cx).await?;
            let current=rt.app().playback().snapshot().window.unwrap().current.unwrap();
            request(h,"plugins.disable",json!({"id":PLUGIN_ID}),cx).await?;wait(h,cx,|a,_|!a.rhine.active).await?;snapshot(h,&out,"06-disabled-experience",cx)?;
            anyhow::ensure!(rt.app().playback().snapshot().window.unwrap().current.unwrap().entry_id==current.entry_id);
            let markers=rt.app().paths().data_dir.join("logs/problem-markers.log");
            for _ in 0..35 {
                if fs::read_to_string(&markers)?.contains("problem.context-complete"){break;}
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
            let markers=fs::read_to_string(markers)?.lines().map(serde_json::from_str::<Value>).collect::<Result<Vec<_>,_>>()?;
            let marked=markers.iter().find(|e|e["event"]=="problem.marked").ok_or_else(||anyhow::anyhow!("missing problem.marked"))?;
            anyhow::ensure!(markers.iter().any(|e|e["event"]=="problem.context-complete"&&e["details"]["markerId"]==marked["details"]["markerId"]));
            let service=rt.clone();let bundle=out.join("diagnostics.zip");
            let job=cx.update(|cx|gpui_tokio::Tokio::spawn(cx,twilight_core::diagnostics_bundle::export(service,bundle)));
            let bundle=job.await??;anyhow::ensure!(fs::metadata(&bundle)?.len()>0);
            fs::write(out.join("diagnostics-receipt.json"),serde_json::to_vec_pretty(&json!({"markerId":marked["details"]["markerId"],"beforeSeconds":120,"afterSeconds":30,"contextCompleted":true,"archive":bundle}))?)?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"backend":"bridge-pcm","radioMouseCrud":true,"playlistMouseCreate":true,"onlineMouseSearchAndPlay":true,"savedRemoteSource":true,"favorite":true,"themeMouseCreateApply":true,"themeEditRevisionFence":true,"themePersisted":true,"dspMouseCreateApply":true,"dspEngineRevision":ack.revision,"dspNodePersisted":true,"diagnosticsMouseMark":true,"disabledProviderRejected":true,"savedProviderRehydrated":true,"disabledRhineRetainsOccurrence":true,"profile":profile}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;*done.lock().unwrap()=Some(outcome);cx.update(|cx|cx.quit());}).detach();
    });
    io.block_on(shutdown.shutdown_async())?;
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("missing services receipt"))?
}
