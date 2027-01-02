//! Unmodified bundled NCM package in the restricted host; media and upstream are synthetic and local.
#[path = "search_probe_input.rs"] mod search_input;
use super::{
    lyrics_settings_probe::{click, frame, hidden},
    *,
};
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::Path,
};
const PLUGIN: &str = "com.twilightecho.provider.ncm";
static WEB_ATTEMPTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
type H = WindowHandle<TwilightDesktopApp>;
fn fixture(addr: SocketAddr, path: &str) -> anyhow::Result<Value> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )?;
    let mut raw = String::new();
    s.read_to_string(&mut raw)?;
    let body = raw
        .split_once("\r\n\r\n")
        .ok_or_else(|| anyhow::anyhow!("no response"))?
        .1;
    if raw
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        Ok(serde_json::from_str(
            body.lines()
                .nth(1)
                .ok_or_else(|| anyhow::anyhow!("no fixture body"))?,
        )?)
    } else {
        Ok(serde_json::from_str(body)?)
    }
}
fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    Ok(h.update(cx,|v,_,cx|{
 let g=v.shared.lock().unwrap();let s=&g.streaming;json!({"account":v.provider_accounts.read(cx).observed(),"rows":s.search_tracks.iter().map(|t|json!({"id":t.id,"title":t.title,"artist":t.artist})).collect::<Vec<_>>(),"busy":s.search_status.busy,"actionError":s.search_status.action_error,"notice":s.search_status.notice,"controls":cx.global::<twilight_ui::audit::NativeUiAudit>().elements.keys().filter(|n|n.starts_with("accounts-")||n.starts_with("search-play")).collect::<Vec<_>>()})
})?)
}
async fn wait(h: H, cx: &mut AsyncApp, cond: impl Fn(&Value) -> bool) -> anyhow::Result<Value> {
    let until = Instant::now() + Duration::from_secs(18);
    loop {
        frame(h, cx).await?;
        let s = state(h, cx)?;
        if cond(&s) {
            return Ok(s);
        }
        anyhow::ensure!(Instant::now() < until, "UI did not settle: {s}");
    }
}
fn shot(h: H, out: &Path, n: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{n}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    fs::write(
        out.join(format!("{n}.json")),
        serde_json::to_vec_pretty(&state(h, cx)?)?,
    )?;
    Ok(())
}
async fn invoke(
    rt: &Arc<TwilightRuntime>,
    method: &'static str,
    args: Vec<Value>,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    let rt = rt.clone();
    Ok(gpui_tokio::Tokio::spawn(cx, async move {
        rt.plugin_manager()
            .invoke_provider(PLUGIN, "ncm", method, &args, None)
            .await
    })
    .await??)
}
fn queue(rt: &TwilightRuntime) -> anyhow::Result<Value> {
    let pb = rt.app().playback();
    let s = pb.snapshot();
    let window = s.window.ok_or_else(|| anyhow::anyhow!("no queue"))?;
    let rows = twilight_core::twilight_db::queue::read_queue_page(
        rt.app().db(),
        &window.queue.id,
        0,
        100,
    )?;
    Ok(
        json!({"queue":window.queue.id,"current":window.current.map(|e|e.entry_id),"items":rows.items.iter().map(|e|json!({"entry":e.entry_id,"track":e.track_id})).collect::<Vec<_>>() }),
    )
}
async fn pcm(
    h: H,
    rt: &TwilightRuntime,
    expected: &str,
    hz: f32,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    let p = rt.app().playback();
    let native = p.native().ok_or_else(|| anyhow::anyhow!("bridge absent"))?;
    let until = Instant::now() + Duration::from_secs(18);
    let mut samples = Vec::new();
    loop {
        frame(h, cx).await?;
        let s = p.snapshot();
        if let Some(e) = s.window.as_ref().and_then(|w| w.current.as_ref())
            && (e.track_id.ends_with(expected)
                || e.snapshot_json
                    .as_ref()
                    .is_some_and(|v| v.contains(expected)))
        {
            for _ in 0..8 {
                let Some(pkt) = native.engine.pull_bridge_pcm_timeline(2048, 2, 16384)? else {
                    break;
                };
                let channels = pkt.pcm_info.channels.max(1) as usize;
                let rate = pkt.pcm_info.sample_rate as f32;
                for f in pkt.pcm_samples.chunks(channels) {
                    samples.push(f[0]);
                }
                if samples.len() >= 8192 {
                    let peak = samples.iter().copied().fold(0f32, |p, s| p.max(s.abs()));
                    let freq = samples
                        .windows(2)
                        .filter(|w| w[0] <= 0. && w[1] > 0.)
                        .count() as f32
                        * rate
                        / samples.len() as f32;
                    if peak > 0.005 && (freq - hz).abs() < 15. {
                        return Ok(
                            json!({"track":e.track_id,"entry":e.entry_id,"frames":samples.len(),"rate":rate,"channels":channels,"peak":peak,"frequency":freq,"expectedHz":hz,"backend":native.engine.playback_info()?.output_info.actual_backend}),
                        );
                    }
                    samples.clear();
                }
            }
        }
        anyhow::ensure!(
            Instant::now() < until,
            "no {hz} Hz audio for {expected}: clock {:?} queue {:?}",
            s.clock,
            queue(rt)
        );
    }
}
async fn exercise(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: &Path,
    addr: SocketAddr,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let hwnd = h.update(cx, |_, w, _| {
        crate::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { super::settings_navigation_probe::size_hidden(hwnd, 1120, 900) })
        .await?;
    h.update(cx, |v, _, cx| v.show_accounts(Some("ncm".into()), true, cx))?;
    let mut auth = wait(h, cx, |s| {
        matches!(
            s["account"]["page"].as_str(),
            Some("notice" | "ready" | "detail")
        )
    })
    .await?;
    shot(h, out, "01-account", cx)?;
    if auth["account"]["page"] == "notice" {
        click(h, "accounts-notice-accept", cx)?;
        auth = wait(h, cx, |s| {
            matches!(s["account"]["page"].as_str(), Some("ready" | "error"))
        }).await?;
    }
    anyhow::ensure!(WEB_ATTEMPTS.load(std::sync::atomic::Ordering::Relaxed) == 1);
    anyhow::ensure!(auth["account"]["page"] == "ready", "WebView2 failure blocked QR: {auth}");
    anyhow::ensure!(auth["account"]["connected"] != true);
    shot(h, out, "02-pending-qr", cx)?;
    fixture(addr, "/qa/expire")?;
    let tick = |cx: &mut AsyncApp| {
        h.update(cx, |v, _, cx| {
            v.provider_accounts.update(cx, |a, cx| a.fixture_tick(cx))
        })
    };
    tick(cx)?;
    wait(h, cx, |s| s["account"]["page"] == "expired").await?;
    click(h, "accounts-qr-refresh", cx)?;
    wait(h, cx, |s| s["account"]["page"] == "ready").await?;
    anyhow::ensure!(WEB_ATTEMPTS.load(std::sync::atomic::Ordering::Relaxed) == 1);
    anyhow::ensure!(fixture(addr, "/qa/trace")?.as_array()
        .is_some_and(|events| events.iter().any(|e| e["qrIssued"] == 2)));
    shot(h, out, "02b-refreshed-qr", cx)?;
    fixture(addr, "/qa/approve")?;
    tick(cx)?;
    wait(h, cx, |s| s["account"]["page"] == "success").await?;
    let logged = invoke(&rt, "checkLogin", vec![], cx).await?;
    anyhow::ensure!(
        rt.plugin_manager()
            .settings_repository()
            .get(PLUGIN, "cookie")?
            .is_some(),
        "account confirmation did not persist"
    );
    anyhow::ensure!(
        logged["loggedIn"] == true && logged["profile"]["userId"] == 41021,
        "QA login did not take effect ({:?})",
        logged["loggedIn"]
    );
    h.update(cx, |v, _, cx| {
        v.close_accounts(cx);
        v.show_accounts(Some("ncm".into()), true, cx)
    })?;
    wait(h, cx, |v| v["account"]["page"] == "profile" && v["account"]["connected"] == true).await?;
    cx.update(|cx| cx.set_global(crate::provider_accounts::CaptureTime(1000.)));
    shot(h, out, "03-signed-in", cx)?;
    h.update(cx, |v, _, cx| {
        v.close_accounts(cx);
        v.navigate_to_page("search", cx);
        v.start_search_page(false, cx);
    })?;
    frame(h, cx).await?;
    h.update(cx, |v, _, cx| {
        v.handle_streaming_action(StreamingAction::SetSearchSource("ncm".into()), cx);
        v.handle_streaming_action(StreamingAction::SubmitSearch("月光".into()), cx);
    })?;
    let results = wait(h, cx, |s| {
        s["busy"] == false && s["rows"].as_array().is_some_and(|a| a.len() == 3)
    })
    .await?;
    anyhow::ensure!(
        results["rows"][1]["id"]
            .as_str()
            .unwrap_or("")
            .contains("502")
    );
    shot(h, out, "04-results", cx)?;
    rt.app().playback().set_volume(0.75)?;
    search_input::activate_song(h, 1, cx)?;
    let selected = pcm(h, &rt, "502", 660., cx).await?;
    let committed = queue(&rt)?;
    shot(h, out, "05-selected", cx)?;
    fs::write(
        out.join("selected-pcm.json"),
        serde_json::to_vec_pretty(
            &json!({"selected":selected,"queue":committed,"package":"1.1.4"}),
        )?,
    )?;
    // Explicitly test provider-level refusal on a different recording (no previously authorized cached URL).
    fixture(addr, "/qa/fault?mode=entitlement")?;
    let refusal = invoke(
        &rt,
        "getPlaybackUrl",
        vec![
            json!({"id":"ncm:503","ncmSongId":503}),
            json!({"quality":"hires"}),
        ],
        cx,
    )
    .await;
    anyhow::ensure!(
        refusal.is_err()
            || refusal
                .as_ref()
                .is_ok_and(|v| v.is_null() || v.get("url").is_none() && !v.is_string()),
        "denied request returned media"
    );
    anyhow::ensure!(queue(&rt)? == committed);
    fixture(addr, "/qa/fault?mode=none")?;
    let fault = out.join("profile/unavailable-503");
    fs::write(&fault, b"fixture-only")?;
    search_input::activate_song(h, 2, cx)?;
    let fail = wait(h, cx, |s| {
        s["actionError"].as_str().is_some_and(|e| !e.is_empty())
    })
    .await?;
    shot(h, out, "06-media-failed", cx)?;
    let failed_queue = queue(&rt)?;
    fs::write(
        out.join("failure-queue.json"),
        serde_json::to_vec_pretty(
            &json!({"queueBefore":committed,"queueAfter":failed_queue,"error":fail["actionError"]}),
        )?,
    )?;
    anyhow::ensure!(
        failed_queue == committed,
        "media 503 changed the committed queue"
    );
    fs::remove_file(fault)?;
    // Retry the existing occurrence, not a new search/queue replacement.
    let entry = committed["items"][2]["entry"].as_str().unwrap().to_string();
    let rr = rt.clone();
    let id = entry.clone();
    gpui_tokio::Tokio::spawn(cx, async move {
        rr.app().playback().jump_to_queue_entry(&id, true)
    })
    .await??;
    let retry = pcm(h, &rt, "503", 880., cx).await?;
    let restored = queue(&rt)?;
    anyhow::ensure!(
        restored["queue"] == committed["queue"]
            && restored["items"] == committed["items"]
            && restored["current"] == entry,
        "retry replaced queue members"
    );
    shot(h, out, "06-retry-playing", cx)?;
    fs::write(
        out.join("retry-pcm.json"),
        serde_json::to_vec_pretty(&json!({"retry":retry,"queue":restored}))?,
    )?;
    h.update(cx, |v, _, cx| v.show_accounts(Some("ncm".into()), true, cx))?;
    wait(h, cx, |s| s["account"]["page"] == "profile").await?;
    click(h, "accounts-logout", cx)?;
    frame(h, cx).await?;
    shot(h, out, "07-confirm-logout", cx)?;
    click(h, "accounts-logout", cx)?;
    wait(h, cx, |s| {
        s["account"]["connected"] == false && s["account"]["busy"] == false
    })
    .await?;
    shot(h, out, "08-signed-out", cx)?;
    let read = invoke(&rt, "checkLogin", vec![], cx).await?;
    anyhow::ensure!(
        read["loggedIn"] == false
            && rt
                .plugin_manager()
                .settings_repository()
                .get(PLUGIN, "cookie")?
                .is_none(),
        "logout left a persisted session"
    );
    let trace = fixture(addr, "/qa/trace")?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"version":"1.1.4","loginId":41021,"denyKeptQueue":true,"media503KeptQueue":true,"retry":retry,"loginSessionWasStored":true,"logoutRemovedStoredSession":true,"logoutPersisted":read["loggedIn"]==false,"pcm":selected,"upstream":trace}),
        )?,
    )?;
    Ok(())
}
pub fn run(out: PathBuf, base: String) -> anyhow::Result<()> {
    let addr: SocketAddr = base
        .strip_prefix("http://")
        .ok_or_else(|| anyhow::anyhow!("expected loopback"))?
        .parse()?;
    anyhow::ensure!(addr.ip().is_loopback());
    fs::create_dir(&out)?;
    let profile = out.join("profile");
    fs::create_dir(&profile)?;
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/plugins/ncm-provider");
    let bundled = profile.join("bundled");
    let target = bundled.join(PLUGIN);
    fs::create_dir_all(&target)?;
    for n in ["plugin.json", "index.mjs"] {
        fs::copy(src.join(n), target.join(n))?;
    }
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = io.block_on(async {
        let mut config = twilight_core::TwilightRuntimeConfig::isolated(profile.join("app"), None);
        config.offline_ncm_media = Some(profile.clone());
        config.native_engine = Some(Arc::new(twilight_core::tae::Engine::new()?));
        config.bundled_plugins_dir = Some(bundled);
        // A detected WebView2 runtime can still reject a required COM interface.
        config.official_ncm_login_available = true;
        config.official_sign_in = Some(|_| {
            Box::pin(async {
                WEB_ATTEMPTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_NOINTERFACE,
                ).to_string())
            })
        });
        config.auto_activate_bundled_providers = false;
        config.ncm_gateway_config =
            twilight_core::twilight_plugins::ncm::gateway::NcmGatewayConfig {
                domain: base.clone(),
                api_domain: base.clone(),
                xeapi_domain: base.clone(),
                clientlog_domain: base.clone(),
                nos_upload_domain: base,
                allow_loopback_http: true,
                ..Default::default()
            };
        let rt = TwilightRuntime::new(config)?;
        let native = rt
            .app()
            .playback()
            .native()
            .ok_or_else(|| anyhow::anyhow!("native Bridge absent"))?;
        let output = twilight_core::tae::OutputConfig {
            output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        };
        native.engine.set_output_backend(&output.output)?;
        native.engine.set_output_device(&output.device_id)?;
        native.engine.set_output_config(&output)?;
        rt.app().playback().apply_output_config(output)?;
        rt.app().update_settings(|s| {
            s.onboarding_completed = true;
            s.watch_library = false;
            s.smtc_enabled = false;
        })?;
        rt.plugin_manager().discover_plugins().await?;
        rt.plugin_manager().ensure_plugin_active(PLUGIN).await?;
        Ok::<_, anyhow::Error>(rt)
    })?;
    let done = Arc::new(Mutex::new(None));
    let saved = done.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default())
            .publish_initialized_registry(cx);
        let mut opts = main_window_options(cx);
        opts.show = false;
        opts.focus = false;
        let w = cx.open_window_sync(opts, |w, cx| {
            cx.new(|cx| TwilightDesktopApp::new(None, w, cx))
        });
        match w {
            Ok(h) => {
                cx.spawn(async move |cx| {
                    let result = Box::pin(exercise(h, rt.clone(), &out, addr, cx)).await;
                    if let Err(e) = &result {
                        let _ = fs::write(out.join("failure.txt"), format!("{e:#}"));
                        eprintln!("{e:#}");
                    }
                    if result.is_err() {
                        let _ = shot(h, &out, "failure", cx);
                    }
                    let _ = h.update(cx, |_, w, _| w.remove_window());
                    let shutdown = rt.clone();
                    let _ = gpui_tokio::Tokio::spawn(
                        cx,
                        async move { shutdown.shutdown_async().await },
                    )
                    .await;
                    *saved.lock().unwrap() = Some(result);
                    cx.update(|cx| cx.quit());
                })
                .detach();
            }
            Err(e) => {
                *saved.lock().unwrap() = Some(Err(e));
                cx.quit();
            }
        }
    });
    let result = done
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("window did not finish"))?;
    result
}
