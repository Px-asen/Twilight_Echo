use super::*;
async fn settle(h: H, cx: &mut AsyncApp, ms: u64) -> anyhow::Result<()> {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx)
        })?;
        cx.background_executor()
            .timer(Duration::from_millis(28))
            .await;
    }
    Ok(())
}
fn save(h: H, cx: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<Value> {
    let d = cx.update_window(h.into(), |_, w, cx| {
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let v = rise_rows(a, w);
        w.render_to_image()?
            .save(out.join(format!("usage-{name}.png")))?;
        Ok::<_, anyhow::Error>(v)
    })??;
    fs::write(
        out.join(format!("usage-{name}.json")),
        serde_json::to_vec_pretty(&d)?,
    )?;
    Ok(d)
}
fn park(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: gpui::point(px(8.), px(160.)),
                ..Default::default()
            }),
            cx,
        )
    })?;
    Ok(())
}
pub(super) async fn exercise(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |a, _, cx| a.open_onboarding(cx))?;
    settle(h, cx, 340).await?;
    click(h, "onb-primary", cx)?;
    park(h, cx)?;
    settle(h, cx, 1500).await?;
    let a = save(h, cx, out, "default")?;
    anyhow::ensure!(a["card-3"]["scale"] == 1.);
    click(h, "onb-usage-local", cx)?;
    park(h, cx)?;
    settle(h, cx, 650).await?;
    let s = save(h, cx, out, "selected")?;
    anyhow::ensure!(
        s["card-1"]["class"] == "onb-card is-selected"
            && s["card-2"]["alpha"]
                .as_f64()
                .is_some_and(|v| (v - 0.55).abs() < 0.001)
            && s["card-2"]["scale"]
                .as_f64()
                .is_some_and(|v| (v - 0.985).abs() < 0.001),
        "selected appearance not restored: {s}"
    );
    if std::env::var_os("TWILIGHT_GPUI_WIZARD_USAGE_PAINT_ONLY").is_some() {
        return Ok(());
    }
    resize(h, 760., 720., cx).await?;
    settle(h, cx, 400).await?;
    let n = save(h, cx, out, "minimum")?;
    let rect = |k: &str, col: usize| n[k]["layout"][col].as_f64().unwrap();
    anyhow::ensure!(
        (rect("row-4", 2) - 540.).abs() < 1.
            && (rect("card-1", 2) - 168.).abs() < 1.
            && (rect("card-3", 1) - rect("card-1", 1)).abs() < 1.,
        "real 760px main-window geometry: {n}"
    );
    Ok(())
}
