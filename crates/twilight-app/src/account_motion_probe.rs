//! The two hosts use the same disconnected QR provider; no external credentials or requests.
use super::*;
use crate::provider_accounts::CaptureTime;
#[path="account_feedback_probe.rs"] mod feedback;
pub(super) fn install(rt: &TwilightRuntime, out: &Path) -> anyhow::Result<tokio::runtime::Runtime> {
    let src = out.join("tide-provider");
    fs::create_dir_all(&src)?;
    fs::write(
        src.join("plugin.json"),
        serde_json::to_vec(
            &json!({"id":"com.example.tide-motion","name":"Tide Radio","version":"1.0.0","description":"Local motion fixture","author":"Twilight QA","license":"MIT","type":["provider"],"main":"index.mjs","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}),
        )?,
    )?;
    fs::write(
        src.join("index.mjs"),
        if std::env::var_os("TWILIGHT_GPUI_ACCOUNT_FEEDBACK").is_some(){include_str!("../../../scripts/fixtures/gpui-account-feedback-provider.mjs")}else{include_str!("../../../scripts/fixtures/gpui-account-motion-provider.mjs")},
    )?;
    rt.app().update_settings(|s| s.developer_mode = true)?;
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        rt.plugin_manager()
            .install_dev_directory(&src, true)
            .await?;
        rt.plugin_manager().discover_plugins().await?;
        rt.plugin_manager()
            .ensure_plugin_active("com.example.tide-motion")
            .await?;
        anyhow::ensure!(
            rt.plugin_manager()
                .list_registered_providers()
                .await
                .iter()
                .any(|p| p.id == if std::env::var_os("TWILIGHT_GPUI_ACCOUNT_FEEDBACK").is_some(){"harbor-form"}else{"tide-motion"}),
            "Tide Radio did not register"
        );
        Ok::<_, anyhow::Error>(())
    })?;
    Ok(runtime)
}
async fn wait(h: H, target: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let start = Instant::now();
    loop {
        let s = h.update(cx, |a, w, cx| {
            let owner = a.provider_accounts.read(cx);
            let mut s = owner.observed();
            s["message"] = json!(owner.fixture_display_error());
            w.refresh();
            s
        })?;
        if s["page"] == target {
            cx.update_window(h.into(), |_, w, cx| {
                w.draw(cx).clear(cx);
            })?;
            return Ok(());
        }
        anyhow::ensure!(
            start.elapsed() < Duration::from_secs(19),
            "waiting for {target}: {s}"
        );
        cx.background_executor()
            .timer(Duration::from_millis(45))
            .await;
    }
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    if std::env::var_os("TWILIGHT_GPUI_ACCOUNT_FEEDBACK").is_some(){return feedback::exercise(h,out,rt,cx).await}
    // Match the measured client area of the nonactivating reference window.
    resize(h, 1056., 728., cx).await?;
    h.update(cx, |a, _, cx| {
        a.show_accounts(Some("tide-motion".into()), false, cx)
    })?;
    wait(h, "notice", cx).await?;
    click(h, "accounts-notice-accept", cx)?;
    wait(h, "ready", cx).await?;
    let start = Instant::now();
    while cx.update_window(h.into(), |_, w, cx| {
        twilight_ui::content_switch::entering(w, cx, "main-route-motion", "@login")
    })? {
        anyhow::ensure!(
            start.elapsed() < Duration::from_secs(3),
            "account route did not settle"
        );
        cx.background_executor()
            .timer(Duration::from_millis(30))
            .await;
    }
    let mut states = serde_json::Map::new();
    for (stage, t) in [
        ("ready", 0),
        ("ready", 600),
        ("ready", 1200),
        ("ready", 2200),
        ("scanned", 500),
        ("off", 800),
    ] {
        if stage == "scanned" {
            wait(h, "scanned", cx).await?;
        }
        if stage == "off" {
            rt.app()
                .update_settings(|s| s.motion_preference = twilight_core::MotionPreference::Off)?;
            h.update(cx, |a, _, cx| a.sync_shell_chrome(cx))?;
        }
        let (p, image) = cx.update_window(h.into(), |_, w, cx| {
            cx.set_global(CaptureTime(t as f32));
            w.refresh();
            w.draw(cx).clear(cx);
            let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let mut s = serde_json::from_str::<Value>(
                audit
                    .values
                    .get("account-ornaments")
                    .ok_or_else(|| anyhow::anyhow!("no account ink"))?,
            )?;
            s["qr"] = json!(audit.elements.get("accounts-qr-frame"));
            Ok::<_, anyhow::Error>((s, w.render_to_image()?))
        })??;
        let key = format!("{stage}-{t}");
        image.save(out.join(format!("{key}.png")))?;
        states.insert(key, p);
    }
    fs::write(
        out.join("account-motion.json"),
        serde_json::to_vec_pretty(&states)?,
    )?;
    anyhow::ensure!(
        states["ready-0"]["scan"][1] == -8.
            && states["ready-1200"]["scan"][1] == 176.
            && states["scanned-500"]["scan"].is_null()
            && states["off-800"]["dot"].is_null(),
        "wrong QR sweep or static fallback"
    );
    Ok(())
}
