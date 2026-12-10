//! Hidden native account / library controls, backed by fixed original plugin packages.
#[path = "search_probe_input.rs"] mod search_input;
use super::{
    lyrics_settings_probe::{click, frame, hidden, key},
    *,
};
use anyhow::{Result, ensure};
use gpui::AsyncApp;
use serde_json::{Value, json};
type H = WindowHandle<TwilightDesktopApp>;
async fn input(h: H, cx: &mut AsyncApp, id: &str, value: &str) -> Result<()> {
    click(h, id, cx)?;
    key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let mut k = gpui::Keystroke::parse("a")?;
        k.key_char = Some(value.into());
        w.dispatch_keystroke(k, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
fn observed(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx,|v,_,cx|{let a=v.provider_accounts.read(cx).observed();let l=v.provider_library.read(cx).observed();json!({"page":a["page"],"signed":a["connected"],"error":a["hasError"],"confirm":a["confirmLogout"],"active":l["provider"],"members":l["count"],"filtered":l["filtered"],"busy":l["busy"]})})
}
async fn wait(h: H, cx: &mut AsyncApp, name: &str, ok: impl Fn(&Value) -> bool) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(18);
    loop {
        frame(h, cx).await?;
        let v = observed(h, cx)?;
        if ok(&v) {
            return Ok(());
        }
        ensure!(Instant::now() < until, "{name}: {v}");
    }
}
fn shot(h: H, cx: &mut AsyncApp, out: &std::path::Path, name: &str) -> Result<()> {
    cx.update_window(h.into(), |_, w, _| {
        hidden(w)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&observed(h, cx)?)?,
    )?;
    Ok(())
}
async fn flow(
    h: H,
    cx: &mut AsyncApp,
    out: &std::path::Path,
    source: &str,
    rt: &Arc<TwilightRuntime>,
) -> Result<()> {
    let show = |v: &mut TwilightDesktopApp, cx: &mut Context<TwilightDesktopApp>| {
        v.show_accounts(Some(source.into()), true, cx)
    };
    h.update(cx, |v, _, cx| show(v, cx))?;
    wait(h, cx, "form", |v| v["page"] == "server").await?;
    shot(h, cx, out, "01-server")?;
    input(
        h,
        cx,
        "accounts-server-url",
        &std::env::var("TWILIGHT_SELFHOST_SERVER")?,
    )
    .await?;
    input(
        h,
        cx,
        "accounts-server-user",
        &std::env::var("TWILIGHT_SELFHOST_USER")?,
    )
    .await?;
    input(h, cx, "accounts-server-password", "bad-test-password").await?;
    click(h, "accounts-server-submit", cx)?;
    wait(h, cx, "rejection", |v| v["error"] == true).await?;
    shot(h, cx, out, "02-rejected")?;
    input(
        h,
        cx,
        "accounts-server-password",
        &std::env::var("TWILIGHT_SELFHOST_SECRET")?,
    )
    .await?;
    click(h, "accounts-server-submit", cx)?;
    wait(h, cx, "connected", |v| {
        v["signed"] == true || v["page"] == "success"
    })
    .await?;
    h.update(cx, |v, _, cx| {
        v.close_accounts(cx);
        show(v, cx)
    })?;
    wait(h, cx, "profile", |v| v["page"] == "profile").await?;
    shot(h, cx, out, "03-profile")?;
    h.update(cx, |v, _, cx| {
        v.navigate_to_page("search", cx);
        v.start_search_page(false, cx);
    })?;
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        frame(h, cx).await?;
        if h.update(cx, |v, _, _| {
            v.search_sources.iter().any(|p| p.id == source)
        })? {
            break;
        }
        ensure!(Instant::now() < until, "source unavailable for search");
    }
    h.update(cx, |v, _, cx| {
        v.handle_streaming_action(StreamingAction::SetSearchSource(source.to_owned()), cx);
        v.handle_streaming_action(StreamingAction::SubmitSearch("灯塔夜航".into()), cx);
    })?;
    let until = Instant::now() + Duration::from_secs(15);
    let index = loop {
        frame(h, cx).await?;
        if let Some(i) = h.update(cx, |v, _, _| {
            let m = v.shared.lock().unwrap();
            let rows = &m.streaming.search_tracks;
            if !m.streaming.search_loading && rows.len() == 2 {
                rows.iter().position(|r| r.artist == "林澄")
            } else {
                None
            }
        })? {
            break i;
        }
        ensure!(
            Instant::now() < until,
            "search did not render both recording identities"
        );
    };
    shot(h, cx, out, "03a-search")?;
    search_input::activate_song(h, index, cx)?;
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        frame(h, cx).await?;
        if rt
            .app()
            .playback()
            .snapshot()
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .is_some_and(|t| t.track_id.ends_with("r106"))
        {
            let pcm = rt
                .app()
                .playback()
                .native()
                .unwrap()
                .engine
                .pull_bridge_audio(2048)?;
            if pcm.info.pcm.playing != 0
                && pcm
                    .bytes
                    .chunks_exact(4)
                    .any(|s| f32::from_le_bytes(s.try_into().unwrap()).abs() > 0.00001)
            {
                fs::write(
                    out.join("search-selected.json"),
                    serde_json::to_vec_pretty(
                        &json!({"selected":"r106","artist":"林澄","resultCount":2,"bytes":pcm.bytes.len(),"channels":pcm.info.pcm.channels,"rate":pcm.info.pcm.sample_rate}),
                    )?,
                )?;
                break;
            }
        }
        ensure!(
            Instant::now() < until,
            "selected search result produced no native audio"
        );
    }
    shot(h, cx, out, "03b-search-playing")?;
    rt.app().playback().pause()?;
    h.update(cx, |v, _, cx| v.navigate_to_page("library", cx))?;
    wait(h, cx, "library", |v| {
        v["active"] == source && v["busy"] == false
    })
    .await?;
    shot(h, cx, out, "04-library")?;
    click(h, "stream-card-night", cx)?;
    wait(h, cx, "playlist", |v| {
        v["members"] == 107 && v["busy"] == false
    })
    .await?;
    shot(h, cx, out, "05-playlist")?;
    input(h, cx, "stream-filter", "灯塔夜航").await?;
    wait(h, cx, "two rows", |v| v["filtered"] == 2).await?;
    shot(h, cx, out, "06-filtered")?;
    click(h, "stream-row-play-1", cx)?;
    let until = Instant::now() + Duration::from_secs(15);
    let engine = &rt.app().playback().native().unwrap().engine;
    loop {
        frame(h, cx).await?;
        let state = rt.app().playback().snapshot();
        if let Some(t) = state.window.as_ref().and_then(|w| w.current.as_ref())
            && t.track_id.ends_with("r106")
        {
            let p = engine.pull_bridge_audio(2048)?;
            if p.info.pcm.playing != 0
                && p.bytes
                    .chunks_exact(4)
                    .any(|s| f32::from_le_bytes(s.try_into().unwrap()).abs() > 0.00001)
            {
                ensure!(p.info.pcm.channels == 2 && p.info.pcm.sample_rate == 48000);
                fs::write(
                    out.join("selected.json"),
                    serde_json::to_vec_pretty(
                        &json!({"idSuffix":"r106","artist":"林澄","pcmBytes":p.bytes.len(),"sampleRate":48000,"channels":2}),
                    )?,
                )?;
                break;
            }
        }
        ensure!(
            Instant::now() < until,
            "clicked recording did not yield selected Bridge PCM"
        );
    }
    shot(h, cx, out, "07-playing")?;
    rt.app().playback().pause()?;
    h.update(cx, |v, _, cx| show(v, cx))?;
    wait(h, cx, "open profile", |v| v["page"] == "profile").await?;
    click(h, "accounts-logout", cx)?;
    wait(h, cx, "confirm", |v| v["confirm"] == true).await?;
    shot(h, cx, out, "08-confirm")?;
    click(h, "accounts-logout", cx)?;
    wait(h, cx, "logout", |v| {
        v["signed"] == false && v["page"] != "profile"
    })
    .await?;
    shot(h, cx, out, "09-logged-out")?;
    Ok(())
}
pub fn run(out: PathBuf, bundled: PathBuf) -> Result<()> {
    let source = std::env::var("TWILIGHT_SELFHOST_SOURCE")?;
    ensure!(matches!(source.as_str(), "jellyfin" | "navidrome"));
    fs::create_dir_all(&out)?;
    let profile = out.join("profile");
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let ex = tokio::runtime::Runtime::new()?;
    let rt = ex.block_on(async {
        let mut config = twilight_core::TwilightRuntimeConfig::isolated(profile, None);
        config.bundled_plugins_dir = Some(bundled);
        config.native_engine = Some(Arc::new(twilight_core::tae::Engine::new()?));
        let rt = TwilightRuntime::new(config)?;
        let native = rt.app().playback().native().unwrap();
        let output = twilight_core::tae::OutputConfig {
            output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        };
        native.engine.set_output_backend(&output.output)?;
        native.engine.set_output_device(&output.device_id)?;
        native.engine.set_output_config(&output)?;
        rt.app().playback().apply_output_config(output)?;
        ensure!(native.engine.playback_info()?.output_info.actual_backend == "bridge-pcm");
        rt.app().update_settings(|s| {
            s.onboarding_completed = true;
            s.watch_library = false;
            s.streaming_active_provider = source.clone()
        })?;
        rt.plugin_manager().discover_plugins().await?;
        rt.plugin_manager()
            .ensure_plugin_active(&format!("com.twilightecho.provider.{source}"))
            .await?;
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
            let r = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.show = false;
                    o.focus = false;
                    cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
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
                flow(h, cx, &out, &source, &rt).await
            }
            .await;
            let runtime = rt.clone();
            let _ =
                gpui_tokio::Tokio::spawn(cx, async move { runtime.shutdown_async().await }).await;
            *done.lock().unwrap() = Some(r);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no window completion"))?
}
