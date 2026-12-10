//! One isolated real window per built-in home. Scroll and click the actual
//! chart/feature/radio controls; screenshots use the original display recipe.
use super::*;
use twilight_ui::audit::NativeUiAudit;
async fn delay(cx: &AsyncApp, ms: u64) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await
}
fn draw(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    Ok(cx.update_window(h.into(),|_,w,cx|{
 let a=cx.global_mut::<NativeUiAudit>();a.elements.retain(|k,_|!k.starts_with("station-thumb-")&&!k.starts_with("stream-flow-hit-disc-station"));a.values.retain(|k,_|!k.starts_with("station-art-")&&!k.starts_with("station-sleeve-")&&!k.starts_with("station-arrow-"));w.refresh();w.draw(cx).clear(cx);
 let a=cx.global::<NativeUiAudit>();let nodes=a.elements.iter().filter(|(k,_)|k.starts_with("station-thumb-")||k.starts_with("stream-flow-hit-disc-station")||k.starts_with("disc-feature-")).filter_map(|(k,b)|Some((k.clone(),json!(b.first()?)))).collect::<serde_json::Map<_,_>>();let art=a.values.iter().filter(|(k,_)|k.starts_with("station-art-")||k.starts_with("station-sleeve-")||k.starts_with("station-arrow-")).filter_map(|(k,v)|Some((k.clone(),serde_json::from_str::<Value>(v).ok()?))).collect::<serde_json::Map<_,_>>();json!({"nodes":nodes,"art":art,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"dpi":w.scale_factor()})})?)
}
async fn align(h: H, key: &str, cx: &mut AsyncApp) -> anyhow::Result<[f32; 4]> {
    for _ in 0..35 {
        let s = draw(h, cx)?;
        let b = serde_json::from_value::<[f32; 4]>(s["nodes"][key].clone()).ok();
        if let Some(b) = b
            && (b[1] - 225.).abs() < 4.
        {
            return Ok(b);
        }
        let dy = b.map(|b| 225. - b[1]).unwrap_or(-310.).clamp(-780., 780.);
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(w.viewport_size().width.as_f32() * 0.55), px(407.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(dy))),
                    ..Default::default()
                }),
                cx,
            );
        })?;
        delay(cx, 85).await;
    }
    let s = draw(h, cx)?;
    let b = serde_json::from_value::<[f32; 4]>(s["nodes"][key].clone())
        .with_context(|| format!("missing {key}: {s}"))?;
    anyhow::ensure!(
        b[1] >= 60. && b[1] < 610.,
        "scroll target not visible {key}: {b:?}"
    );
    Ok(b)
}
fn snap(h: H, out: &Path, n: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let s = draw(h, cx)?;
    cx.update_window(h.into(), |_, w, _| {
        anyhow::ensure!(
            w.is_visible()
                && unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                    != crate::capture::extract_window_hwnd(w).unwrap()
        );
        w.render_to_image()?.save(out.join(format!("{n}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    fs::write(
        out.join(format!("{n}.json")),
        serde_json::to_vec_pretty(&s)?,
    )?;
    Ok(s)
}
fn move_to(h: H, x: f32, y: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: gpui::point(px(x), px(y)),
                ..Default::default()
            }),
            cx,
        );
    })?;
    Ok(())
}
async fn tile(h: H, ix: usize, click: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let s = draw(h, cx)?;
    let b: [f32; 4] =
        serde_json::from_value(s["nodes"][format!("stream-flow-hit-disc-station-{ix}")].clone())?;
    let x = b[0] + b[2] * 0.55;
    let y = b[1] + b[3] * 0.45;
    if click {
        super::flow::press(h, gpui::point(px(x), px(y)), cx)
    } else {
        move_to(h, x, y, cx)
    }
}
async fn set_tone(h: H, mode: &'static str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx,|a,_,_|push_event(&a.event_queue,AppEvent::AppearanceDomainEvent(Event::SettingsCommand(twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::SetThemeMode(mode.into())))))?;
    for _ in 0..50 {
        if cx.update(|cx| twilight_ui::ActiveThemeState::global(cx).palette.is_dark)
            == (mode == "dark")
        {
            return Ok(());
        }
        delay(cx, 55).await
    }
    anyhow::bail!("theme not applied: {mode}")
}
async fn playing(rt: &TwilightRuntime, prefix: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let mut last = Value::Null;
    for _ in 0..75 {
        if let Some(q) = rt.app().playback().snapshot().window {
            last = json!({"id":q.current.as_ref().map(|t|&t.track_id),"total":q.queue.total,"index":q.queue.index});
            if last["id"].as_str().is_some_and(|v| v.starts_with(prefix)) {
                rt.app().playback().pause()?;
                return Ok(last);
            }
        }
        delay(cx, 65).await
    }
    anyhow::bail!("wrong station action {prefix}: {last}")
}
pub(super) async fn run(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    hwnd: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    use twilight_core::MotionPreference::{Full, Off, Reduced};
    resize(h, hwnd, 1180, cx).await?;
    route(h, cx).await?;
    ready(h, "sections", json!(3), cx).await?;
    h.update(cx, |_, w, _| {
        crate::capture::present_motion_fixture(w, 1180., 727.)
    })??;
    crate::app_controller::navigation_motion_probe::resize(h, 1180., 727., cx).await?;
    set(h, rt, Full, cx).await?;
    delay(cx, 700).await;
    let presentation =
        std::env::var("TWILIGHT_GPUI_STATION_ART").unwrap_or_default() == "presentation";
    let mut choices = vec![];
    if std::env::var_os("TWILIGHT_GPUI_STATION_EMPTY").is_some() {
        let key = "stream-flow-hit-disc-station-1";
        align(h, key, cx).await?;
        move_to(h, 22., 58., cx)?;
        delay(cx, 240).await;
        let rest = snap(h, out, "empty-light", cx)?;
        anyhow::ensure!([1, 2].into_iter().all(|i| {
            let s = &rest["art"][format!("station-art-{i}")];
            s["placeholder"] == true && s["layers"].as_array().is_some_and(|a| a.len() == 1)
        }));
        tile(h, 1, false, cx).await?;
        delay(cx, 560).await;
        snap(h, out, "empty-hover", cx)?;
        move_to(h, 22., 58., cx)?;
        set_tone(h, "dark", cx).await?;
        align(h, key, cx).await?;
        move_to(h, 22., 58., cx)?;
        delay(cx, 290).await;
        snap(h, out, "empty-dark", cx)?;
        tile(h, 1, true, cx).await?;
        let q = playing(rt, "meridian:4-", cx).await?;
        fs::write(
            out.join("empty-actions.json"),
            serde_json::to_vec_pretty(&json!({"completed":true,"played":q}))?,
        )?;
        return Ok(());
    }
    if std::env::var_os("TWILIGHT_GPUI_STATION_EDGE").is_some() {
        let key = "stream-flow-hit-disc-station-1";
        align(h, key, cx).await?;
        move_to(h, 22., 58., cx)?;
        delay(cx, 300).await;
        let rest: [f32; 4] = serde_json::from_value(draw(h, cx)?["nodes"][key].clone())?;
        cx.update(|cx| cx.set_global(crate::discovery_pages::StationCapture(120)));
        tile(h, 1, false, cx).await?;
        delay(cx, 90).await;
        let state = snap(h, out, "hover-120", cx)?;
        let now: [f32; 4] = serde_json::from_value(state["nodes"][key].clone())?;
        let x = now[0] + now[2] * 0.48;
        let y = now[1] + 0.55;
        anyhow::ensure!(y < rest[1] - 0.5, "not an entering edge {now:?} / {rest:?}");
        super::flow::press(h, gpui::point(px(x), px(y)), cx)?;
        let q = playing(rt, "meridian:4-", cx).await?;
        cx.update(|cx| {
            cx.remove_global::<crate::discovery_pages::StationCapture>();
        });
        set(h, rt, Off, cx).await?;
        crate::app_controller::navigation_motion_probe::resize(h, 620., 727., cx).await?;
        align(h, key, cx).await?;
        move_to(h, 18., 58., cx)?;
        delay(cx, 120).await;
        let narrow = snap(h, out, "narrow-rest", cx)?;
        anyhow::ensure!(
            narrow["art"]["station-art-1"]["hover"] == 0.
                && narrow["art"]["station-art-2"]["hover"] == 0.
        );
        fs::write(
            out.join("edge-action.json"),
            serde_json::to_vec_pretty(
                &json!({"completed":true,"edge":[x,y],"rest":rest,"moving":now,"played":q}),
            )?,
        )?;
        return Ok(());
    }
    if presentation {
        snap(h, out, "presentation-hero", cx)?;
        align(h, "station-thumb-quick-0", cx).await?;
        snap(h, out, "presentation-quick", cx)?;
        align(h, "station-thumb-feature-1-0", cx).await?;
        let s = snap(h, out, "presentation-feature", cx)?;
        let b: [f32; 4] = serde_json::from_value(s["nodes"]["station-thumb-feature-1-0"].clone())?;
        super::flow::press(
            h,
            gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.)),
            cx,
        )?;
        choices.push(playing(rt, "meridian:4-", cx).await?)
    } else {
        align(h, "stream-flow-hit-disc-station-1", cx).await?;
        move_to(h, 22., 76., cx)?;
        snap(h, out, "light-rest", cx)?;
        tile(h, 1, false, cx).await?;
        delay(cx, 70).await;
        snap(h, out, "hover-early", cx)?;
        delay(cx, 600).await;
        snap(h, out, "hover-held", cx)?;
        move_to(h, 22., 76., cx)?;
        delay(cx, 270).await;
        for (policy, label) in [(Reduced, "reduced"), (Off, "off")] {
            set(h, rt, policy, cx).await?;
            tile(h, 2, false, cx).await?;
            delay(cx, 160).await;
            snap(h, out, &format!("{label}-hover"), cx)?;
            move_to(h, 22., 76., cx)?;
            delay(cx, 100).await;
            snap(h, out, &format!("{label}-rest"), cx)?;
        }
        set_tone(h, "dark", cx).await?;
        align(h, "stream-flow-hit-disc-station-1", cx).await?;
        delay(cx, 300).await;
        snap(h, out, "dark-rest", cx)?;
        set_tone(h, "pureWhite", cx).await?;
        align(h, "stream-flow-hit-disc-station-1", cx).await?;
        tile(h, 1, true, cx).await?;
        choices.push(playing(rt, "meridian:4-", cx).await?);
        tile(h, 2, true, cx).await?;
        choices.push(playing(rt, "meridian:5-", cx).await?);
        move_to(h, 22., 76., cx)?;
        align(h, "station-thumb-chart-0", cx).await?;
        snap(h, out, "legacy-chart", cx)?;
        crate::app_controller::navigation_motion_probe::resize(h, 620., 727., cx).await?;
        align(h, "stream-flow-hit-disc-station-1", cx).await?;
        move_to(h, 18., 58., cx)?;
        delay(cx, 120).await;
        snap(h, out, "narrow-rest", cx)?;
    }
    fs::write(
        out.join("station-actions.json"),
        serde_json::to_vec_pretty(
            &json!({"completed":true,"presentation":presentation,"played":choices}),
        )?,
    )?;
    Ok(())
}
