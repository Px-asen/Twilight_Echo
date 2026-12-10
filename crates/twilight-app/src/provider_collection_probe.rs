//! Multiple independent restricted providers in one ordinary persisted registry and main window.
use super::{
    lyrics_settings_probe::{click, frame, hidden},
    *,
};
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap},
    path::Path,
};
type H = WindowHandle<TwilightDesktopApp>;
const FULL: &[(&str, &str, &str)] = &[
    ("ncm", "ncm", "1.1.4"),
    ("bilibili", "bili", "0.1.18"),
    ("jellyfin", "jellyfin", "0.1.1"),
    ("kugou", "kugou", "0.3.0"),
    ("navidrome", "navidrome", "1.0.0"),
    ("qishui", "qishui", "0.4.6"),
    ("qqmusic", "qq", "0.3.2"),
    ("ytmusic", "ytm", "1.0.5"),
];
fn id(s: &str) -> String {
    format!("com.twilightecho.provider.{s}")
}
fn snapshot(h: H, out: &Path, n: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{n}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn inv(rt: &Arc<TwilightRuntime>, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let r = rt.clone();
    Ok(gpui_tokio::Tokio::spawn(cx,async move{let m=r.plugin_manager();let mut ds=BTreeMap::new();let mut ps=BTreeMap::new();
 for d in m.list_descriptors().await{ds.insert(d.manifest.id.clone(),json!({"version":d.manifest.version,"builtIn":d.built_in,"enabled":d.enabled,"requested":d.requested_enabled,"status":d.status,"error":d.error,"source":d.source,"manifest":d.paths.manifest_path.file_name().unwrap_or_default()}));}
 for p in m.list_registered_providers().await{ps.insert(p.id.clone(),json!({"plugin":p.plugin_id,"name":p.name,"methods":p.supported_methods,"capabilities":p.capabilities}));}
 json!({"packages":ds,"providers":ps})}).await?)
}
async fn wait_inventory(
    h: H,
    rt: &Arc<TwilightRuntime>,
    p: &str,
    enabled: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let until = Instant::now() + Duration::from_secs(25);
    loop {
        frame(h, cx).await?;
        let v = inv(rt, cx).await?;
        if v["providers"].as_object().unwrap().contains_key(p) == enabled {
            return Ok(());
        }
        anyhow::ensure!(
            Instant::now() < until,
            "provider {p} expected {enabled}: {}",
            v["packages"]
        );
    }
}
fn check(v: &Value, off: bool) -> anyhow::Result<()> {
    let d = v["packages"].as_object().unwrap();
    let p = v["providers"].as_object().unwrap();
    anyhow::ensure!(
        d.len() == 8 && p.len() == if off { 7 } else { 8 },
        "registry counts {} / {}",
        d.len(),
        p.len()
    );
    for (slug, source, version) in FULL {
        let obj = &d[&id(slug)];
        let enabled = !off || *source != "ytm";
        anyhow::ensure!(
            obj["version"] == *version
                && obj["enabled"] == enabled
                && obj["builtIn"] == (*slug == "ncm"),
            "wrong package state {slug}: {obj}"
        );
        if enabled {
            anyhow::ensure!(
                p[*source]["plugin"] == id(slug)
                    && p[*source]["methods"]
                        .as_array()
                        .is_some_and(|a| !a.is_empty()),
                "provider identity crossed for {source}"
            )
        } else {
            anyhow::ensure!(!p.contains_key(*source));
        }
    }
    Ok(())
}
async fn sources(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    tag: &str,
    off: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let v = inv(rt, cx).await?;
    check(&v, off)?;
    h.update(cx, |a, _, cx| {
        a.set_active_tool(Some(TitleBarTool::Plugins), cx);
        a.handle_plugins_domain_event(super::plugins_controller::Event::HydratePlugins, cx);
    })?;
    frame(h, cx).await?;
    frame(h, cx).await?;
    snapshot(h, out, &format!("{tag}-extensions"), cx)?;
    h.update(cx, |a, _, cx| {
        a.set_active_tool(None, cx);
        a.navigate_to_page("search", cx);
        a.start_search_page(false, cx);
    })?;
    let until = Instant::now() + Duration::from_secs(15);
    let opts = loop {
        frame(h, cx).await?;
        let opt = h.update(cx, |a, _, _| {
            serde_json::to_value(&a.shared.lock().unwrap().streaming.search_status.sources).unwrap()
        })?;
        let p = v["providers"].as_object().unwrap();
        let listing = opt.to_string();
        if p.keys().all(|id| listing.contains(&format!("\"{id}\""))) {
            break opt;
        }
        anyhow::ensure!(
            Instant::now() < until,
            "picker lost registered provider: {opt}"
        );
    };
    h.update(cx, |a, _, cx| {
        a.handle_streaming_action(StreamingAction::ToggleSearchSource(true), cx)
    })?;
    frame(h, cx).await?;
    if off {
        anyhow::ensure!(
            !opts.to_string().contains("\"ytm\""),
            "disabled YTM remained selectable"
        )
    };
    snapshot(h, out, &format!("{tag}-sources"), cx)?;
    fs::write(
        out.join(format!("{tag}.json")),
        serde_json::to_vec_pretty(
            &json!({"registry":v,"searchChoices":opts,"noPhysicalAudio":true}),
        )?,
    )?;
    Ok(())
}
async fn api(
    rt: &Arc<TwilightRuntime>,
    slug: &'static str,
    src: &'static str,
    method: &'static str,
    args: Vec<Value>,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    let r = rt.clone();
    Ok(gpui_tokio::Tokio::spawn(cx, async move {
        r.plugin_manager()
            .invoke_provider(&id(slug), src, method, &args, None)
            .await
    })
    .await??)
}
async fn stage(
    h: H,
    rt: &Arc<TwilightRuntime>,
    root: &Path,
    out: &Path,
    kind: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let hwnd = h.update(cx, |_, w, _| {
        crate::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { super::settings_navigation_probe::size_hidden(hwnd, 1264, 875) })
        .await?;
    if kind == "install" {
        let before = inv(rt, cx).await?;
        anyhow::ensure!(
            before["packages"].as_object().unwrap().len() == 1
                && before["providers"]["ncm"]["plugin"] == id("ncm"),
            "fresh profile not isolated: {before}"
        );
        h.update(cx, |a, _, cx| {
            a.set_active_tool(Some(TitleBarTool::Plugins), cx);
            a.handle_plugins_domain_event(super::plugins_controller::Event::HydratePlugins, cx);
        })?;
        frame(h, cx).await?;
        let mut previews = vec![];
        for (slug, src, ver) in &FULL[1..] {
            let plugin = id(slug);
            let package = root.join("tep").join(format!("{plugin}-{ver}.tep"));
            anyhow::ensure!(package.is_file());
            let path = package.to_string_lossy().into_owned();
            h.update(cx, |a, _, cx| {
                a.handle_plugin_action(PluginAction::InstallTepPackage, cx);
                a.handle_plugin_action(
                    PluginAction::SubmitInstallPath {
                        kind: "tep".into(),
                        path,
                    },
                    cx,
                )
            })?;
            let until = Instant::now() + Duration::from_secs(12);
            let preview = loop {
                frame(h, cx).await?;
                let modal = super::plugins_controller::PLUGIN_OVERLAY_STORE
                    .read()
                    .active_modal
                    .clone();
                if let Some(c) = modal.as_ref().and_then(|s| match s {
                    twilight_shell::hub_pages::PluginModalState::InstallConfirm(c) => Some(c),
                    _ => None,
                }) {
                    break c.clone();
                }
                anyhow::ensure!(Instant::now() < until, "no preview for {plugin}: {modal:?}");
            };
            anyhow::ensure!(
                preview.plugin_id == plugin
                    && preview.version == *ver
                    && !preview.built_in_blocked
                    && !preview.permissions.is_empty(),
                "wrong .tep confirmation: {plugin}"
            );
            previews.push(json!({"id":preview.plugin_id,"version":preview.version,"permissions":preview.permissions,"signatureStatus":preview.signature_status,"blocked":preview.built_in_blocked}));
            if *slug == "bilibili" {
                snapshot(h, out, "install-permissions", cx)?;
            }
            click(h, "plug-modal-install-confirm", cx)?;
            wait_inventory(h, rt, src, true, cx).await?;
            let until = Instant::now() + Duration::from_secs(10);
            while super::plugins_controller::PLUGIN_OVERLAY_STORE
                .read()
                .active_modal
                .is_some()
            {
                frame(h, cx).await?;
                anyhow::ensure!(Instant::now() < until, "install UI did not finish {plugin}");
            }
        }
        fs::write(
            out.join("previews.json"),
            serde_json::to_vec_pretty(&previews)?,
        )?;
        sources(h, rt, out, "all-enabled", false, cx).await?;
        h.update(cx, |a, _, cx| {
            a.set_active_tool(Some(TitleBarTool::Plugins), cx);
            a.handle_plugin_action(
                PluginAction::TogglePluginEnabled {
                    plugin_id: id("ytmusic"),
                    enabled: false,
                },
                cx,
            );
        })?;
        wait_inventory(h, rt, "ytm", false, cx).await?;
        sources(h, rt, out, "disabled-before-restart", true, cx).await?;
    } else {
        sources(h, rt, out, "disabled-after-restart", true, cx).await?;
        h.update(cx, |a, _, cx| {
            a.set_active_tool(Some(TitleBarTool::Plugins), cx);
            a.handle_plugin_action(
                PluginAction::TogglePluginEnabled {
                    plugin_id: id("ytmusic"),
                    enabled: true,
                },
                cx,
            );
        })?;
        wait_inventory(h, rt, "ytm", true, cx).await?;
        sources(h, rt, out, "restored", false, cx).await?;
        let mgr = rt.plugin_manager().settings_repository();
        mgr.set(
            &id("ncm"),
            "cookie",
            json!("MUSIC_U=collection-session-stub"),
            false,
        )?;
        mgr.set(
            &id("ytmusic"),
            "cookie",
            json!("SAPISID=collection-other-session"),
            false,
        )?;
        // The two packages use the same setting key. A real logout must remove only the owning package's key.
        api(rt, "ncm", "ncm", "logout", vec![], cx).await?;
        anyhow::ensure!(
            mgr.get(&id("ncm"), "cookie")?.is_none()
                && mgr.get(&id("ytmusic"), "cookie")?.is_some(),
            "NCM logout modified neighbour session"
        );
        anyhow::ensure!(
            api(rt, "ncm", "ncm", "checkLogin", vec![], cx).await?["loggedIn"] == false
        );
        api(rt, "ytmusic", "ytm", "logout", vec![], cx).await?;
        anyhow::ensure!(mgr.get(&id("ytmusic"), "cookie")?.is_none());
        check(&inv(rt, cx).await?, false)?;
        fs::write(
            out.join("session-isolation.json"),
            serde_json::to_vec_pretty(
                &json!({"first":"ncm","neighbour":"ytm","sameKey":"cookie","firstCleared":true,"neighbourRetained":true,"neighbourOwnLogoutCleared":true,"allEightStillRegistered":true}),
            )?,
        )?;
    }
    Ok(())
}
pub fn run(root: PathBuf, kind: String, base: String) -> anyhow::Result<()> {
    anyhow::ensure!(matches!(kind.as_str(), "install" | "restart"));
    let addr: std::net::SocketAddr = base
        .strip_prefix("http://")
        .ok_or_else(|| anyhow::anyhow!("only loopback fixture"))?
        .parse()?;
    anyhow::ensure!(addr.ip().is_loopback());
    let out = root.join(&kind);
    fs::create_dir(&out)?;
    let profile = root.join("profile");
    if kind == "install" {
        fs::create_dir(&profile)?
    } else {
        anyhow::ensure!(profile.is_dir())
    }
    let bundled = root.join("bundled");
    if kind == "install" {
        let d = bundled.join("ncm-provider");
        fs::create_dir_all(&d)?;
        let src =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/plugins/ncm-provider");
        for n in ["plugin.json", "index.mjs"] {
            fs::copy(src.join(n), d.join(n))?;
        }
    }
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = io.block_on(async {
        let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
        cfg.bundled_plugins_dir = Some(bundled);
        cfg.offline_bilibili_fixture = true;
        cfg.ncm_gateway_config = twilight_core::twilight_plugins::ncm::gateway::NcmGatewayConfig {
            domain: base.clone(),
            api_domain: base.clone(),
            xeapi_domain: base.clone(),
            clientlog_domain: base.clone(),
            nos_upload_domain: base,
            allow_loopback_http: true,
            ..Default::default()
        };
        let rt = TwilightRuntime::new(cfg)?;
        rt.app().update_settings(|s| {
            s.onboarding_completed = true;
            s.watch_library = false;
            s.smtc_enabled = false;
        })?;
        rt.initialize_async().await?;
        Ok::<_, anyhow::Error>(rt)
    })?;
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default())
            .publish_initialized_registry(cx);
        let mut o = main_window_options(cx);
        o.focus = false;
        o.show = false;
        let w = cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)));
        match w {
            Ok(h) => {
                cx.spawn(async move |cx| {
                    let job = Box::pin(stage(h, &rt, &root, &out, &kind, cx)).await;
                    if let Err(e) = &job {
                        let _ = snapshot(h, &out, "failure", cx);
                        let _ = fs::write(out.join("failure.txt"), format!("{e:#}"));
                        let _ = fs::write(
                            out.join("failure-state.json"),
                            serde_json::to_vec_pretty(&inv(&rt, cx).await.unwrap_or(Value::Null))
                                .unwrap(),
                        );
                    }
                    let _ = h.update(cx, |_, w, _| w.remove_window());
                    let r = rt.clone();
                    let _ =
                        gpui_tokio::Tokio::spawn(cx, async move { r.shutdown_async().await }).await;
                    *done.lock().unwrap() = Some(job);
                    cx.update(|cx| cx.quit());
                })
                .detach();
            }
            Err(e) => {
                *done.lock().unwrap() = Some(Err(e));
                cx.quit();
            }
        }
    });
    let r = result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("unfinished profile probe"))?;
    r
}

