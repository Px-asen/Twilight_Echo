//! Fixed original providers and their native account screens. Hidden GPUI frame ticks never touch Windows input.
use super::{
    lyrics_settings_probe::{click, frame, hidden},
    *,
};
use anyhow::{Result, ensure};
use gpui::AsyncApp;
use serde_json::{Value, json};
use std::path::Path;
#[path="qq_private_probe.rs"]
mod qq_private;
type H = WindowHandle<TwilightDesktopApp>;
fn state(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx,|v,_,cx|{let owner=v.provider_accounts.read(cx);let pending=owner.fixture_poll_pending();let a=owner.observed();json!({"page":a["page"],"pending":pending,"hasError":a["hasError"],"message":owner.fixture_display_error(),"signedIn":a["connected"],"confirm":a["confirmLogout"],"provider":a["provider"]})})
}
async fn wait(h: H, cx: &mut AsyncApp, label: &str, ok: impl Fn(&Value) -> bool) -> Result<Value> {
    let until = Instant::now() + Duration::from_secs(18);
    loop {
        frame(h, cx).await?;
        let s = state(h, cx)?;
        if ok(&s) {
            return Ok(s);
        }
        ensure!(Instant::now() < until, "{label}: {s}");
    }
}
fn shot(h: H, out: &Path, stage: &str, cx: &mut AsyncApp) -> Result<()> {
    cx.update_window(h.into(), |_, w, _| {
        hidden(w)?;
        w.render_to_image()?
            .save(out.join(format!("{stage}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    fs::write(
        out.join(format!("{stage}.json")),
        serde_json::to_vec_pretty(&state(h, cx)?)?,
    )?;
    Ok(())
}
async fn has(h: H, cx: &mut AsyncApp, id: &str) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        frame(h, cx).await?;
        if cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key(id)
        }) {
            return Ok(());
        }
        ensure!(Instant::now() < until, "missing control {id}");
    }
}
async fn flow(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    source: &str,
    phase: &str,
    pkg: &str,
) -> Result<()> {
    if phase=="library" {ensure!(source=="qq");return qq_private::flow(h,cx,out,rt).await}
    let show = |v: &mut TwilightDesktopApp, cx: &mut Context<TwilightDesktopApp>| {
        v.show_accounts(Some(source.to_owned()), true, cx)
    };
    h.update(cx, |v, _, cx| show(v, cx))?;
    if phase == "reopen" {
        wait(h, cx, "persisted login", |v| {
            v["signedIn"] == true && v["page"] == "profile"
        })
        .await?;
        shot(
            h,
            out,
            if source == "qq" {
                "12-reopened"
            } else {
                "06-reopened"
            },
            cx,
        )?;
        click(h, "accounts-logout", cx)?;
        wait(h, cx, "confirm", |v| v["confirm"] == true).await?;
        shot(
            h,
            out,
            if source == "qq" {
                "13-confirm"
            } else {
                "07-confirm"
            },
            cx,
        )?;
        click(h, "accounts-logout", cx)?;
        wait(h, cx, "signed out", |v| {
            v["signedIn"] == false && v["page"] != "profile"
        })
        .await?;
        shot(
            h,
            out,
            if source == "qq" {
                "14-logged-out"
            } else {
                "08-logged-out"
            },
            cx,
        )?;
        if source == "qq" {
            ensure!(
                rt.plugin_manager()
                    .settings_repository()
                    .get(pkg, "auth")?
                    .is_none()
                    && rt
                        .plugin_manager()
                        .settings_repository()
                        .get(pkg, "native-device")?
                        .is_none(),
                "QQ logout did not remove its session and device"
            );
        }
        return Ok(());
    }
    wait(h, cx, "notice", |v| v["page"] == "notice").await?;
    if phase == "after-logout" {
        shot(
            h,
            out,
            if source == "qq" {
                "15-still-logged-out"
            } else {
                "09-still-logged-out"
            },
            cx,
        )?;
        return Ok(());
    }
    shot(h, out, "01-consent", cx)?;
    click(h, "accounts-notice-accept", cx)?;
    if source == "qq" {
        wait(h, cx, "QQ disclaimer required", |v| {
            v["page"] == "error" && v["signedIn"] == false
        })
        .await?;
        shot(h, out, "02-no-disclaimer", cx)?;
        h.update(cx, |v, _, cx| {
            v.navigate_to_page("plugins", cx);
            v.handle_plugins_domain_event(super::plugins_controller::Event::HydratePlugins, cx);
        })?;
        let gear = format!("plug-set-{pkg}");
        has(h, cx, &gear).await?;
        click(h, &gear, cx)?;
        has(h, cx, "plug-panel-submit-0").await?;
        click(h, "plug-panel-submit-0", cx)?;
        has(h, cx, "plug-set-opt-disclaimer-1").await?;
        shot(h, out, "03-plugin-consent", cx)?;
        click(h, "plug-set-opt-disclaimer-1", cx)?;
        frame(h, cx).await?;
        click(h, "plug-settings-save", cx)?;
        frame(h, cx).await?;
        let saved = rt
            .plugin_manager()
            .settings_repository()
            .get(pkg, "disclaimer")?;
        ensure!(
            saved
                .as_ref()
                .and_then(|s| s["disclaimerVersion"].as_str())
                .is_some(),
            "QQ settings consent was not persisted"
        );
        h.update(cx, |v, _, cx| show(v, cx))?;
        wait(h, cx, "account again", |v| v["page"] == "notice").await?;
        click(h, "accounts-notice-accept", cx)?;
        wait(h, cx, "QQ QR subscribed", |v| {
            v["page"] == "ready" && v["signedIn"] == false
        })
        .await?;
        shot(h, out, "04-qr-issued", cx)?;
        async fn tick(h: H, cx: &mut AsyncApp, expected: &str) -> Result<()> {
            h.update(cx, |v, _, cx| {
                v.provider_accounts.update(cx, |a, cx| a.fixture_tick(cx))
            })?;
            wait(h, cx, "QQ mobile state", |v| {
                v["page"] == expected && v["pending"] == false
            })
            .await?;
            Ok(())
        }
        tick(h, cx, "ready").await?;
        shot(h, out, "05-waiting", cx)?;
        rt.plugin_manager().fixture_qq_phone("cancel")?;
        frame(h, cx).await?;
        tick(h, cx, "expired").await?;
        shot(h, out, "06-canceled", cx)?;
        click(h, "accounts-qr-refresh", cx)?;
        wait(h, cx, "new QR", |v| v["page"] == "ready").await?;
        rt.plugin_manager().fixture_qq_phone("disconnect")?;
        frame(h, cx).await?;
        tick(h, cx, "error").await?;
        shot(h, out, "07-disconnected", cx)?;
        click(h, "accounts-retry", cx)?;
        wait(h, cx, "retry after disconnect", |v| v["page"] == "ready").await?;
        shot(h, out, "08-regenerated", cx)?;
        rt.plugin_manager().fixture_qq_phone("scanned")?;
        frame(h, cx).await?;
        tick(h, cx, "scanned").await?;
        shot(h, out, "09-scanned", cx)?;
        ensure!(
            rt.plugin_manager()
                .settings_repository()
                .get(pkg, "auth")?
                .is_none(),
            "scan recorded an account before phone consent"
        );
        rt.plugin_manager().fixture_qq_phone("authorized")?;
        let until = Instant::now() + Duration::from_secs(9);
        while rt
            .plugin_manager()
            .settings_repository()
            .get(pkg, "auth")?
            .is_none()
        {
            frame(h, cx).await?;
            ensure!(
                Instant::now() < until,
                "QQ exchange did not persist the original package account"
            );
        }
        tick(h, cx, "success").await?;
        shot(h, out, "10-authorized", cx)?;
        h.update(cx, |v, _, cx| {
            v.close_accounts(cx);
            show(v, cx);
        })?;
        wait(h, cx, "QQ profile", |v| {
            v["page"] == "profile" && v["signedIn"] == true
        })
        .await?;
        let until=Instant::now()+Duration::from_secs(6);loop{frame(h,cx).await?;if rt.artwork().observe("https://q.qlogo.cn/headimg_dl?dst_uin=41029&spec=140",twilight_core::ArtworkSize::Grid).is_some(){break}ensure!(Instant::now()<until,"QQ profile avatar did not decode");}
        shot(h, out, "11-profile", cx)?;
        let r = rt.clone();
        let p = gpui_tokio::Tokio::spawn(cx, async move {
            r.plugin_manager()
                .invoke_provider(
                    "com.twilightecho.provider.qqmusic",
                    "qq",
                    "getProfile",
                    &[],
                    None,
                )
                .await
        })
        .await??;
        ensure!(
            p["nickname"] == "海风收藏家" && p["userId"].as_str() == Some("41029"),
            "wrong QQ account after real exchange"
        );
        fs::write(
            out.join("receipt.json"),
            serde_json::to_vec_pretty(
                &json!({"source":"qq","uid":"41029","profile":p["nickname"],"states":["waiting","canceled","disconnect","retry","scanned","authorized"],"mqttSubscribed":true,"disclaimer":true,"phaseBeforePhoneWasGuest":true}),
            )?,
        )?;
        return Ok(());
    }
    wait(h, cx, "QR issued", |v| {
        v["page"] == "ready" && v["signedIn"] == false
    })
    .await?;
    shot(h, out, "02-qr", cx)?;
    for (step, expected) in [
        ("03-waiting", "ready"),
        ("04-scanned", "scanned"),
        ("05-authorized", "success"),
    ] {
        h.update(cx, |v, _, cx| {
            v.provider_accounts.update(cx, |a, cx| a.fixture_tick(cx))
        })?;
        wait(h, cx, step, |v| {
            v["page"] == expected && v["pending"] == false
        })
        .await?;
        shot(h, out, step, cx)?;
    }
    h.update(cx, |v, _, cx| {
        v.close_accounts(cx);
        show(v, cx);
    })?;
    wait(h, cx, "profile", |v| {
        v["page"] == "profile" && v["signedIn"] == true
    })
    .await?;
    shot(h, out, "05b-profile", cx)?;
    let r = rt.clone();
    let p = gpui_tokio::Tokio::spawn(cx, async move {
        r.plugin_manager()
            .invoke_provider(
                "com.twilightecho.provider.bilibili",
                "bili",
                "getProfile",
                &[],
                None,
            )
            .await
    })
    .await??;
    ensure!(
        p["nickname"] == "北岸的听众" && p["userId"] == 41028,
        "did not read fixture account profile"
    );
    fs::write(
        out.join("account.json"),
        serde_json::to_vec_pretty(
            &json!({"uid":p["userId"],"nickname":p["nickname"],"signature":p["signature"],"pollCodes":[86101,86090,0]}),
        )?,
    )?;
    Ok(())
}
pub fn run(out: PathBuf, source: String, phase: String) -> Result<()> {
    let (id, package) = match source.as_str() {
        "bili" => ("com.twilightecho.provider.bilibili", "bilibili-0.1.18"),
        "qq" => ("com.twilightecho.provider.qqmusic", "qqmusic-0.3.2"),
        _ => anyhow::bail!("unknown fixture"),
    };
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
        let bundled = profile.join("bundled");
        twilight_core::twilight_plugins::runtime::official_bili_fixture::install_pinned(
            package,
            &bundled.join(id),
        )?;
        let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
        cfg.offline_bilibili_fixture = true;
        if phase=="library"{cfg.native_engine=Some(Arc::new(twilight_core::tae::Engine::new()?));}
        cfg.bundled_plugins_dir = Some(bundled);
        let rt = TwilightRuntime::new(cfg)?;
        if phase=="library" {
            let n=rt.app().playback().native().unwrap();let output=twilight_core::tae::OutputConfig{output:twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),device_id:"48000/2".into(),..Default::default()};
            n.engine.set_output_backend(&output.output)?;n.engine.set_output_device(&output.device_id)?;n.engine.set_output_config(&output)?;rt.app().playback().apply_output_config(output)?;ensure!(n.engine.playback_info()?.output_info.actual_backend=="bridge-pcm");
        }
        rt.app().update_settings(|s| {
            if phase=="library"{s.streaming_active_provider="qq".into();}
            s.onboarding_completed = true;
            s.watch_library = false;
        })?;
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
                            super::settings_navigation_probe::size_hidden(raw, 1120, 780)
                        })
                        .await?;
                flow(h, cx, &out, &rt, &source, &phase, id).await
            }
            .await;
            if source == "qq" {
                let _ = fs::write(
                    out.join(format!("{phase}-transport.json")),
                    serde_json::to_vec_pretty(&rt.plugin_manager().fixture_qq_calls()).unwrap(),
                );
            }
            let rr = rt.clone();
            let _ = gpui_tokio::Tokio::spawn(cx, async move { rr.shutdown_async().await }).await;
            *done.lock().unwrap() = Some(r);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("missing account workflow result"))?
}
