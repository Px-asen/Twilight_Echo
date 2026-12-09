//! One real window drives CSS animation, pointer hover, policy changes, and a
//! deliberately slow provider. No sleep is substituted for a missing control.
use super::*;
#[path="streaming_flow_probe.rs"] mod flow;
#[path="streaming_station_probe.rs"] mod stations;
async fn delay(cx: &AsyncApp, ms: u64) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await
}
fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx,|app,w,cx|{let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
 let val=|s:&str|a.values.get(s).and_then(|v|serde_json::from_str::<Value>(v).ok()).unwrap_or(Value::Null);
 let mark=|s:&str|a.elements.get(&format!("window:{:?}:{s}",w.window_handle().window_id())).or_else(||a.elements.get(s)).and_then(|v|v.first()).copied();
 json!({"collage":val("legacy-collage"),"disc":val("tls-spin-disc"),"orbit":val("tls-spin-orbit"),"loading":mark("streaming-box-tls-stage"),"discBox":mark("streaming-box-tls-disc"),"titleBox":mark("streaming-box-tls-title"),"beamBox":mark("streaming-box-tls-progress"),
        "page":app.shell.read(cx).model.active_page_id,"policy":app.shell.read(cx).model.bar_motion_ms,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]})
 }).map_err(Into::into)
}
async fn wait_for(
    h: H,
    what: &str,
    cx: &mut AsyncApp,
    f: impl Fn(&Value) -> bool,
) -> anyhow::Result<Value> {
    let start = Instant::now();
    loop {
        let s = state(h, cx)?;
        if f(&s) {
            return Ok(s);
        }
        if start.elapsed() > Duration::from_secs(12) {
            anyhow::bail!("{what} unavailable: {s}")
        }
        delay(cx, 60).await
    }
}
fn snap(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let s = state(h, cx)?;
    cx.update_window(h.into(), |_, w, _| {
        anyhow::ensure!(
            w.is_visible()
                && unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                    != crate::capture::extract_window_hwnd(w).unwrap()
        );
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&s)?,
    )?;
    Ok(s)
}
async fn set(
    h: H,
    rt: &TwilightRuntime,
    m: twilight_core::MotionPreference,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    rt.app().update_settings(|s| s.motion_preference = m)?;
    h.update(cx, |a, _, cx| a.sync_shell_chrome(cx))?;
    cx.update_window(h.into(), |_, w, _| w.refresh())?;
    delay(cx, 400).await;
    Ok(())
}
pub(super) async fn exercise(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    hwnd: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    if std::env::var_os("TWILIGHT_GPUI_STATION_ART").is_some(){return stations::run(h,rt,out,hwnd,cx).await}
    if std::env::var_os("TWILIGHT_GPUI_STREAMING_FLOW").is_some(){return flow::run(h,rt,out,hwnd,cx).await}
    use twilight_core::MotionPreference::{Full, Off, Reduced};
    resize(h, hwnd, 1180, cx).await?;
    route(h, cx).await?;
    ready(h, "sections", json!(3), cx).await?;
    h.update(cx, |_, w, _| {
        crate::capture::present_motion_fixture(w, 1180., 727.)
    })??;
    crate::app_controller::navigation_motion_probe::resize(h, 1180., 727., cx).await?;
    set(h, rt, Full, cx).await?;
    let s = wait_for(h, "three original covers", cx, |s| {
        s["collage"]["cards"]
            .as_array()
            .is_some_and(|v| v.len() == 3 && v.iter().all(|c| c["image"] == true))
    })
    .await?;
    let b = s["collage"]["stage"].as_array().unwrap();
    let p = gpui::point(
        px(b[0].as_f64().unwrap() as f32 + b[2].as_f64().unwrap() as f32 * 0.5),
        px(b[1].as_f64().unwrap() as f32 + b[3].as_f64().unwrap() as f32 * 0.5),
    );
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
    })?;
    let a = snap(h, out, "collage-a", cx)?;
    delay(cx, 3100).await;
    let b = snap(h, out, "collage-b", cx)?;
    anyhow::ensure!(
        a["collage"]["cards"] != b["collage"]["cards"],
        "full pose frozen"
    );
    for (t, n) in [(Reduced, "collage-reduced"), (Off, "collage-off")] {
        set(h, rt, t, cx).await?;
        let a = snap(h, out, n, cx)?;
        delay(cx, 250).await;
        let b = state(h, cx)?;
        anyhow::ensure!(
            a["collage"]["cards"] == b["collage"]["cards"],
            "decoration moving under {n}"
        );
    }
    set(h, rt, Full, cx).await?;
    motion::click_at(h, "legacy-hero-stage", cx)?;
    delay(cx, 720).await;
    anyhow::ensure!(
        h.update(cx, |a, _, cx| a.discovery_pages.read(cx).has_detail())?,
        "stage click failed"
    );
    motion::click_at(h, "tb-back", cx)?;
    delay(cx, 720).await;
    mode(rt, "library-loading", cx).await?;
    h.update(cx, |a, _, cx| a.navigate_to_page("library", cx))?;
    wait_for(h, "original loading stage", cx, |s| {
        s["page"] == "library" && s["loading"].is_array() && s["disc"].is_array()
    })
    .await?;
    delay(cx, 720).await;
    let a = snap(h, out, "loading-a", cx)?;
    delay(cx, 1250).await;
    let b = snap(h, out, "loading-b", cx)?;
    anyhow::ensure!(
        a["disc"] != b["disc"] && a["orbit"] != b["orbit"],
        "record or orbit is frozen: {a} / {b}"
    );
    set(h, rt, Off, cx).await?;
    let quiet = snap(h, out, "loading-off", cx)?;
    anyhow::ensure!(quiet["disc"][0] == 0. && quiet["orbit"][0] == 0.);
    mode(rt, "normal", cx).await?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"completed":true,"cases":["collage-a","collage-b","collage-reduced","collage-off","loading-a","loading-b","loading-off"]}),
        )?,
    )?;
    Ok(())
}
