//! Real search controller and renderer; API and audio CDN replies are confined to offline fixtures.
use super::{
    lyrics_settings_probe::{click, frame, hidden},
    *,
};
use gpui::AsyncApp;
#[path = "official_provider_audio_probe.rs"] mod audio_probe;
#[path = "search_probe_input.rs"] mod search_input;
#[path="official_bili_folder_probe.rs"] mod bili_folders;
#[path="legacy_source_resume_probe.rs"] mod legacy_queue;
#[path = "official_youtube_account_probe.rs"] mod youtube_account;
async fn wait_for(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    kind: &str,
    source: &str,
) -> anyhow::Result<()> {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let (ready,diag)=h.update(cx,|v,_,_|{
            let s=v.shared.lock().unwrap();let m=&s.streaming;
            let diag=serde_json::json!({"source":m.search_source_filter,"choices":m.search_status.sources,"rows":m.search_tracks,"err":m.search_error,"warnings":m.search_status.warnings,"loading":m.search_loading});
            let matched=match kind {
                "ready"=>v.search_sources.iter().any(|p|p.id==source),
                "result"=>m.search_tracks.iter().any(|t| t.title.contains("月光练习曲")),
                _=>m.search_status.warnings.iter().any(|w|w.contains(kind)) || m.search_error.as_ref().is_some_and(|e|e.contains(kind)),
            };(matched&&!m.search_loading,diag)
        })?;
        if ready {
            return Ok(());
        }
        anyhow::ensure!(Instant::now() < until, "{kind}: {diag}");
        frame(h, cx).await?;
    }
}
fn snap(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    out: &std::path::Path,
    name: &str,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, _| {
        hidden(w)?;
        let image = w.render_to_image()?;
        anyhow::ensure!(
            image.width() > 500 && image.height() > 400,
            "uninitialized search window"
        );
        image.save(out.join(format!("gpui-{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    let data=h.update(cx,|v,_,cx|{let s=v.shared.lock().unwrap();let m=&s.streaming;
        serde_json::json!({"query":m.search_query,"source":m.search_source_filter,"rows":m.search_tracks,"rowBounds":cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("search-result-0").and_then(|a|a.first()),"warnings":m.search_status.warnings,"error":m.search_error,
        "accounts":v.provider_accounts.read(cx).observed(),"library":v.provider_library.read(cx).observed(),"discovery":v.discovery_pages.read(cx).observed()})
    })?;
    std::fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&data)?,
    )?;
    Ok(())
}

async fn kugou_workflow(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    rt: &Arc<TwilightRuntime>,
    out: &std::path::Path,
) -> anyhow::Result<()> {
    async fn settled(
        h: WindowHandle<TwilightDesktopApp>,
        cx: &mut AsyncApp,
        stage: &str,
    ) -> anyhow::Result<()> {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            frame(h, cx).await?;
            let data=h.update(cx,|v,_,cx|serde_json::json!({"accounts":v.provider_accounts.read(cx).observed(),"library":v.provider_library.read(cx).observed(),"discovery":v.discovery_pages.read(cx).observed()}))?;
            let ready = match stage {
                "notice" => data["accounts"]["page"] == "notice",
                "qr" => data["accounts"]["page"] == "ready",
                "profile" => {
                    data["accounts"]["page"] == "profile" && data["accounts"]["connected"] == true
                }
                "library" => {
                    data["library"]["provider"] == "kugou" && data["library"]["busy"] == false
                }
                "playlist" => data["library"]["count"] == 55 && data["library"]["busy"] == false,
                "discovery" => {
                    data["discovery"]["items"] == 1 && data["discovery"]["busy"] == false
                }
                "discovery-many" => {
                    data["discovery"]["items"] == 8 && data["discovery"]["busy"] == false
                }
                _ => false,
            };
            if ready {
                return Ok(());
            }
            anyhow::ensure!(Instant::now() < until, "KuGou {stage}: {data}");
        }
    }
    rt.app()
        .update_settings(|s| s.streaming_active_provider = "kugou".into())?;
    h.update(cx, |v, _, cx| {
        v.handle_streaming_action(StreamingAction::RequestLogin("kugou".into()), cx)
    })?;
    settled(h, cx, "notice").await?;
    snap(h, cx, out, "kugou-login-notice")?;
    click(h, "accounts-notice-accept", cx)?;
    settled(h, cx, "qr").await?;
    snap(h, cx, out, "kugou-qr")?;
    h.update(cx, |v, _, cx| v.close_accounts(cx))?;
    // The offline mobile service confirms this synthetic QR. UI polling is suspended while
    // the native window is hidden, so invoke the same provider method without system input.
    let runtime = rt.clone();
    gpui_tokio::Tokio::spawn(cx, async move {
        runtime
            .plugin_manager()
            .invoke_provider(
                "com.twilightecho.provider.kugou",
                "kugou",
                "checkQrLogin",
                &[serde_json::json!("native-kg-login")],
                None,
            )
            .await
    })
    .await??;
    h.update(cx, |v, _, cx| {
        v.show_accounts(Some("kugou".into()), true, cx)
    })?;
    settled(h, cx, "profile").await?;
    snap(h, cx, out, "kugou-profile")?;
    h.update(cx, |v, _, cx| v.navigate_to_page("library", cx))?;
    settled(h, cx, "library").await?;
    snap(h, cx, out, "kugou-library")?;
    click(h, "stream-card-84", cx)?;
    settled(h, cx, "playlist").await?;
    snap(h, cx, out, "kugou-playlist")?;
    h.update(cx, |v, _, cx| v.navigate_to_page("discover", cx))?;
    settled(h, cx, "discovery").await?;
    snap(h, cx, out, "kugou-discovery")?;
    let sparse = cx.update(|cx| cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("disc-card-84").and_then(|b|b.first()).copied()).ok_or_else(||anyhow::anyhow!("missing discovery feature"))?;
    anyhow::ensure!((sparse[3]-340.).abs()<1., "sparse discovery feature must use the source 340px minimum: {sparse:?}");
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{position:gpui::point(px(650.),px(450.)),delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(-200.))),..Default::default()}),cx);Ok::<_,anyhow::Error>(())})??;
    frame(h,cx).await?;
    snap(h,cx,out,"kugou-discovery-scrolled")?;
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{position:gpui::point(px(650.),px(450.)),delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(1000.))),..Default::default()}),cx);Ok::<_,anyhow::Error>(())})??;
    frame(h,cx).await?;
    click(h,"disc-tag-Hi-Res",cx)?;
    settled(h,cx,"discovery-many").await?;
    snap(h,cx,out,"kugou-discovery-many")?;
    let dense = cx.update(|cx| {
        let elements=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        ["disc-card-84","disc-card-85","disc-card-87"].map(|id|elements.get(id).and_then(|b|b.first()).copied())
    });
    anyhow::ensure!(dense[0].is_some_and(|b|b[3]>340.) && dense[1].zip(dense[2]).is_some_and(|(top,bottom)|bottom[1]>top[1]+top[3]),"multi-playlist mosaic rows: {dense:?}");
    fs::write(out.join("kugou-discovery-layouts.json"),serde_json::to_vec_pretty(&serde_json::json!({"single":sparse,"eight":dense,"source":"StreamingDiscovery.vue .disc-feature and .disc-mosaic"}))?)?;
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{position:gpui::point(px(650.),px(450.)),delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(-300.))),..Default::default()}),cx);Ok::<_,anyhow::Error>(())})??;
    frame(h,cx).await?;
    snap(h,cx,out,"kugou-discovery-many-scrolled")?;
    h.update(cx, |v, _, cx| {
        v.navigate_to_page("search", cx);
        v.handle_streaming_action(StreamingAction::SetSearchSource("kugou".into()), cx);
        v.handle_streaming_action(StreamingAction::SubmitSearch("月光".into()), cx);
    })?;
    wait_for(h, cx, "result", "kugou").await?;
    search_input::context_row(h, 0, cx)?;
    frame(h, cx).await?;
    click(h, "search-row-menu-0-item-next", cx)?;
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        frame(h, cx).await?;
        if rt
            .app()
            .playback()
            .snapshot()
            .window
            .as_ref()
            .is_some_and(|w| w.queue.total == 1)
            && h.update(cx, |v, _, _| !v.shared.lock().unwrap().streaming.search_status.busy)?
        {
            break;
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "KuGou context Play Next did not insert recording"
        );
    }
    frame(h, cx).await?;
    rt.app().playback().pause()?;
    let first=rt.app().playback().snapshot().window.unwrap();
    let before=twilight_core::twilight_db::queue::read_queue_page(rt.app().db(),&first.queue.id,0,10)?;
    search_input::context_row(h, 0, cx)?;
    frame(h, cx).await?;
    cx.update_window(h.into(),|_,w,cx|{
        let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements["search-row-menu-0-item-next"][0];
        w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position:gpui::point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.)),..Default::default()}),cx);
    })?;
    frame(h,cx).await?;
    super::lyrics_settings_probe::key(h, "space", cx)?;
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        frame(h, cx).await?;
        if rt
            .app()
            .playback()
            .snapshot()
            .window
            .as_ref()
            .is_some_and(|w| w.queue.total >= 2)
            && h.update(cx, |v, _, _| !v.shared.lock().unwrap().streaming.search_status.busy)?
        {
            break;
        }
        if Instant::now() >= deadline {
            snap(h, cx, out, "kugou-keyboard-failure")?;
            let s = rt.app().playback().snapshot();
            let ui = h.update(cx, |v, w, cx| serde_json::json!({"rootFocused":v.focus_handle.is_focused(w),"busy":v.shared.lock().unwrap().streaming.search_status.busy,"hasFocus":w.focused(cx).is_some()}))?;
            fs::write(out.join("keyboard-failure.json"), serde_json::to_vec_pretty(&serde_json::json!({"queueCount":s.window.as_ref().map(|w|w.queue.total),"ui":ui}))?)?;
            anyhow::bail!("KuGou Space did not activate the selected Play Next menu item");
        }
    }
    let state = rt.app().playback().snapshot();
    anyhow::ensure!(h.update(cx, |v, _, _| v.shared.lock().unwrap().streaming.selected_track_ids.is_empty())?, "menu Space also selected its parent row");
    anyhow::ensure!(
        state.clock.state == twilight_core::PlaybackTransportState::Paused,
        "Space on Play Next also changed playback"
    );
    let queue = state.window.as_ref().unwrap();
    let rows =
        twilight_core::twilight_db::queue::read_queue_page(rt.app().db(), &queue.queue.id, 0, 10)?;
    anyhow::ensure!(rows.items.len() == 2 && rows.items[0].track_id == rows.items[1].track_id);
    anyhow::ensure!(queue.queue.id==first.queue.id && queue.current.as_ref().map(|e|&e.entry_id)==first.current.as_ref().map(|e|&e.entry_id));
    anyhow::ensure!(rows.items[0].entry_id==before.items[0].entry_id && rows.items[1].entry_id!=before.items[0].entry_id,"Play Next did not preserve current occurrence and insert immediately after it");
    snap(h, cx, out, "kugou-keyboard-play-next")?;
    fs::write(
        out.join("kugou-queue.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"entries":rows.items.iter().map(|r|&r.track_id).collect::<Vec<_>>(),"action":"context Play Next","keyboard":"Space KeyDown + KeyUp on menu item","currentOccurrencePreserved":true,"insertedImmediatelyAfterCurrent":true,"state":"paused","output":"bridge-pcm"}),
        )?,
    )?;
    Ok(())
}
pub fn run(out: PathBuf, source: String) -> anyhow::Result<()> {
    if source=="legacy-source-queue"{return legacy_queue::run(out);}
    if source=="electron-active-queue"{return legacy_queue::run_electron(out);}
    let (package, id, required) = match source.as_str() {
        "bili" => (
            "bilibili-0.1.18",
            "com.twilightecho.provider.bilibili",
            Some("请先登录"),
        ),
        "qq" => (
            "qqmusic-0.3.2",
            "com.twilightecho.provider.qqmusic",
            Some("确认"),
        ),
        "ytm" => ("ytmusic-1.0.5", "com.twilightecho.provider.ytmusic", None),
        "kugou" => (
            "kugou-0.3.0",
            "com.twilightecho.provider.kugou",
            Some("确认"),
        ),
        _ => anyhow::bail!("expected bili, qq, kugou or ytm"),
    };
    fs::create_dir(&out)?;
    let profile = tempfile::tempdir()?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.path());
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let ex = tokio::runtime::Runtime::new()?;
    let rt = ex.block_on(async {
        let bundled = profile.path().join("bundled");
        twilight_core::twilight_plugins::runtime::official_bili_fixture::install_pinned(
            package,
            &bundled.join(&source),
        )?;
        let switch_sources=source=="ytm" && std::env::var_os("TWILIGHT_GPUI_SWITCH_SOURCES").is_some();
        if switch_sources {twilight_core::twilight_plugins::runtime::official_bili_fixture::install_pinned("qqmusic-0.3.2",&bundled.join("qq"))?}
        let mut config = twilight_core::TwilightRuntimeConfig::isolated(profile.path(), None);
        config.offline_bilibili_fixture = true;
        config.bundled_plugins_dir = Some(bundled);
        let native_audio = source=="kugou" || std::env::var_os("TWILIGHT_GPUI_PROVIDER_PCM").is_some();
        if native_audio { config.native_engine=Some(Arc::new(twilight_core::tae::Engine::new()?)); }
        let rt = TwilightRuntime::new(config)?;
        if native_audio {
            let native=rt.app().playback().native().unwrap();
            let output=twilight_core::tae::OutputConfig {output:twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),device_id:"48000/2".into(),..Default::default()};
            native.engine.set_output_backend(&output.output)?;
            native.engine.set_output_device(&output.device_id)?;
            native.engine.set_output_config(&output)?;
            rt.app().playback().apply_output_config(output)?;
            anyhow::ensure!(native.router.committed_config().output.as_str()=="bridge-pcm" && native.engine.playback_info()?.output_info.actual_backend=="bridge-pcm");
        }
        rt.app().update_settings(|s| {
            s.onboarding_completed = true;
            s.watch_library = false;
        })?;
        rt.plugin_manager().discover_plugins().await?;
        rt.plugin_manager().ensure_plugin_active(id).await?;
        if switch_sources {
            let qq="com.twilightecho.provider.qqmusic";
            rt.plugin_manager().ensure_plugin_active(qq).await?;
            rt.plugin_manager().settings_repository().set(qq,"disclaimer",serde_json::json!({"disclaimerVersion":"qqmusic-v1"}),false)?;
        }
        if source=="kugou" {
            rt.plugin_manager().settings_repository().set(id,"device",serde_json::json!({"platform":"lite","dfid":"offline-device","guid":"550e8400-e29b-41d4-a716-446655440000","dev":"abc123","mac":"02:00:00:00:00:00","cookies":{}}),false)?;
        }
        Ok::<_, anyhow::Error>(rt)
    })?;
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).expect("fonts");
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default())
            .publish_initialized_registry(cx);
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
                if source=="bili" && std::env::var_os("TWILIGHT_GPUI_BILI_INLINE").is_some() {
                    rt.app().update_settings(|s|s.streaming_active_provider="bili".into())?;
                    return bili_folders::exercise(h,cx,&rt,&out).await;
                }
                h.update(cx, |v, _, cx| {
                    v.navigate_to_page("search", cx);
                    v.start_search_page(false, cx);
                })?;
                wait_for(h, cx, "ready", &source).await?;
                h.update(cx, |v, _, cx| {
                    v.handle_streaming_action(StreamingAction::SetSearchSource(source.clone()), cx);
                    v.handle_streaming_action(StreamingAction::SubmitSearch("月光".into()), cx);
                })?;
                if let Some(required) = required {
                    wait_for(h, cx, required, &source).await?;
                    snap(
                        h,
                        cx,
                        &out,
                        if source == "bili" {
                            "login-required"
                        } else {
                            "consent-required"
                        },
                    )?;
                    if source == "bili" {
                        rt.plugin_manager().settings_repository().set(
                            id,
                            "auth",
                            serde_json::json!({"cookie":"fixture=offline; buvid3=offline"}),
                            false,
                        )?;
                    } else {
                        h.update(cx, |v, _, cx| {
                            v.navigate_to_page("plugins", cx);
                            v.handle_plugins_domain_event(
                                super::plugins_controller::Event::HydratePlugins,
                                cx,
                            );
                        })?;
                        let gear = format!("plug-set-{id}");
                        for _ in 0..20 {
                            frame(h, cx).await?;
                            if cx.update(|cx| {
                                cx.global::<twilight_ui::audit::NativeUiAudit>()
                                    .elements
                                    .contains_key(&gear)
                            }) {
                                break;
                            }
                        }
                        click(h, &gear, cx)?;
                        for _ in 0..20 {
                            frame(h, cx).await?;
                            if cx.update(|cx| {
                                cx.global::<twilight_ui::audit::NativeUiAudit>()
                                    .elements
                                    .contains_key("plug-panel-submit-0")
                            }) {
                                break;
                            }
                        }
                        click(h, "plug-panel-submit-0", cx)?;
                        let until = Instant::now() + Duration::from_secs(10);
                        loop {
                            frame(h, cx).await?;
                            if cx.update(|cx| cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("plug-set-opt-disclaimer-1")) { break; }
                            anyhow::ensure!(Instant::now() < until, "provider consent form did not open");
                        }
                        snap(h, cx, &out, "disclaimer-form")?;
                        click(h, "plug-set-opt-disclaimer-1", cx)?;
                        frame(h, cx).await?;
                        click(h, "plug-settings-save", cx)?;
                        frame(h, cx).await?;
                        let consent = rt.plugin_manager().settings_repository().get(
                            id,
                            if source == "qq" {
                                "disclaimer"
                            } else {
                                "consent"
                            },
                        )?;
                        anyhow::ensure!(
                            consent.is_some_and(|v| v["disclaimerVersion"]
                                == (if source == "qq" {
                                    "qqmusic-v1"
                                } else {
                                    "kugoumusic-v1"
                                })),
                            "visible consent form did not save"
                        );
                        h.update(cx, |v, _, cx| {
                            v.handle_plugin_action(PluginAction::ClosePluginModal, cx);
                            v.navigate_to_page("search", cx);
                        })?;
                    }
                    h.update(cx, |v, _, cx| {
                        v.handle_streaming_action(StreamingAction::SubmitSearch("月光".into()), cx)
                    })?;
                }
                wait_for(h, cx, "result", &source).await?;
                snap(h, cx, &out, "result")?;
                let verify_audio = std::env::var_os("TWILIGHT_GPUI_PROVIDER_PCM").is_some();
                if verify_audio {
                    let registration = rt.plugin_manager().list_registered_providers().await.into_iter().find(|p|p.id==source)
                        .ok_or_else(||anyhow::anyhow!("missing source registration"))?;
                    let track = h.update(cx, |app,_,_| app.search_song_page.as_ref().and_then(|p|p.items.first()).map(|v|v.track.clone()))?
                        .ok_or_else(||anyhow::anyhow!("missing original provider result"))?;
                    fs::write(out.join("reference-input.json"),serde_json::to_vec_pretty(&serde_json::json!({"registration":registration,"track":track}))?)?;
                }
                if source == "kugou" {
                    kugou_workflow(h, cx, &rt, &out).await?;
                }
                h.update(cx, |v, _, cx| {
                    v.handle_streaming_action(StreamingAction::SubmitSearch("离线故障".into()), cx)
                })?;
                wait_for(h, cx, "固定测试", &source).await?;
                snap(h, cx, &out, "upstream-error")?;
                if verify_audio {
                    let d=rt.plugin_manager().worker_diagnostics(Some(id)).await;
                    if let Some(delay)=d.iter().map(|w|w.circuit_remaining_ms).max().filter(|v|*v>0) {
                        anyhow::ensure!(delay<=32_000,"unexpected recovery interval");
                        cx.background_executor().timer(Duration::from_millis(delay+100)).await;
                    }
                    h.update(cx, |v, _, cx| {
                        v.handle_streaming_action(StreamingAction::SubmitSearch("月光".into()), cx)
                    })?;
                    wait_for(h,cx,"result",&source).await?;
                    audio_probe::exercise(h,cx,&rt,&out,&source,id).await?;
                    let diagnostics=rt.plugin_manager().worker_diagnostics(Some(id)).await;
                    fs::write(out.join("after-playback-health.json"),serde_json::to_vec_pretty(&diagnostics)?)?;
                    if diagnostics.iter().any(|w|w.circuit_open) {
                        let (_,log)=rt.plugin_manager().read_plugin_logs(id,Some(20480)).await?;
                        fs::write(out.join("fixture-service-log.txt"),log)?;
                        anyhow::bail!("normal playback opened provider circuit");
                    }
                }
                if source=="bili" && std::env::var_os("TWILIGHT_GPUI_BILI_FOLDERS").is_some(){bili_folders::exercise(h,cx,&rt,&out).await?;}
                if source=="ytm" && std::env::var_os("TWILIGHT_GPUI_SWITCH_SOURCES").is_some(){
                    audio_probe::switch_sources(h,cx,&rt,&out).await?;
                }
                if source == "ytm" {
                    h.update(cx, |v, _, cx| {
                        v.handle_plugins_domain_event(
                            super::plugins_controller::Event::HydratePlugins,
                            cx,
                        );
                        v.navigate_to_page(&format!("plugin-page:{id}:ytmusic-account"), cx);
                    })?;
                    let until = Instant::now() + Duration::from_secs(10);
                    loop {
                        frame(h, cx).await?;
                        let ready = cx.update(|cx| {
                            cx.global::<twilight_ui::audit::NativeUiAudit>()
                                .elements
                                .contains_key("plug-set-field-clientSecret")
                        });
                        if ready {
                            break;
                        }
                        anyhow::ensure!(
                            Instant::now() < until,
                            "YouTube sidebar did not open native account form"
                        );
                    }
                    snap(h, cx, &out, "account-form")?;
                    if std::env::var_os("TWILIGHT_GPUI_YOUTUBE_ACCOUNT").is_some() {
                        youtube_account::exercise(h,cx,&rt,&out).await?;
                    }
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            if let Err(error) = &run { eprintln!("official provider probe: {error:#}"); }
            let _ = fs::write(out.join("probe-result.json"), serde_json::to_vec_pretty(&serde_json::json!({"passed":run.is_ok(),"hidden":true,"source":source,"error":run.as_ref().err().map(|e|format!("{e:#}"))})).unwrap());
            let runtime = rt.clone();
            let _ = gpui_tokio::Tokio::spawn(cx, async move { runtime.shutdown_async().await }).await;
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
