//! Exercise the actual home card, dialog, native graph and focus handles on a hidden Bridge.
use super::*;
fn inspect(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx,|v,w,cx|{hidden(w)?; let p=v.home_signal.panel.as_ref().ok_or_else(||anyhow::anyhow!("no local home signal card"))?.read(cx);
        let b=cx.global::<twilight_ui::audit::NativeUiAudit>();let size=w.viewport_size();Ok(json!({"model":p.data,"open":p.open,"focus":p.focus_label(w),"wire":v.home_signal.wire,
        "card":b.elements.get("home-signal"),"dialog":b.elements.get("home-signal-dialog"),"diagnostics":b.elements.get("home-signal-diagnostics"),"viewport":[size.width.as_f32(),size.height.as_f32()]}))
    })?
}
async fn shot(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    frame(h, cx).await?;
    let d = inspect(h, cx)?;
    h.update(cx, |_, w, _| {
        hidden(w)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&d)?,
    )?;
    Ok(d)
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let press = super::super::live_route_probe::press;
    let key = super::super::lyrics_settings_probe::key;
    let n = rt.app().playback().native().unwrap();
    let verify = || -> anyhow::Result<()> {
        anyhow::ensure!(
            n.router.committed_config().output.as_str() == "bridge-pcm"
                && n.engine.playback_info()?.output_info.actual_backend == "bridge-pcm"
        );
        Ok(())
    };
    verify()?;
    for _ in 0..15 {
        let j = inspect(h, cx)?;
        if j["card"][0][1]
            .as_f64()
            .is_some_and(|y| (44.0..610.0).contains(&y))
        {
            break;
        }
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(720.), px(430.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-1100.))),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
        frame(h, cx).await?;
    }
    let card = shot(h, out, "native-card-idle", cx).await?;
    anyhow::ensure!(card["wire"].is_object(), "no native receipt: {card}");
    press(h, "home-signal", false, cx).await?;
    let idle = shot(h, out, "native-dialog-idle", cx).await?;
    anyhow::ensure!(
        idle["open"] == true && idle["focus"] == "refresh",
        "mouse did not open focus trap: {}",
        idle["focus"]
    );
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(inspect(h, cx)?["focus"] == "card" && inspect(h, cx)?["open"] == false);
    let mut rack = n.dsp.rack_state();
    rack.processing.direct_mode = false;
    rack.processing.dsp_enabled = true;
    rack.processing.crossfeed_enabled = true;
    rack.processing.crossfeed_strength = 0.42;
    rack.graph.enabled = true;
    rack.graph.bypass_all = false;
    rack.graph.nodes = serde_json::from_value(json!([
        {"id":"signal-eq-disabled","type":"equalizer","enabled":false,"params":{"mode":"parametric","bands":[]}},
        {"id":"signal-crossfeed","type":"crossfeed","enabled":true,"params":{"algorithm":"custom","strength":0.42}},
        {"id":"signal-meter","type":"meter","enabled":true,"params":{}}
    ]))?;
    n.dsp.apply_state(rack.processing, rack.graph, true)?;
    verify()?;
    rt.app().playback().play()?;
    key(h, "space", cx)?;
    frame(h, cx).await?;
    let open = inspect(h, cx)?;
    anyhow::ensure!(open["open"] == true, "space did not open card");
    key(h, "tab", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        inspect(h, cx)?["focus"] == "close",
        "tab did not reach close"
    );
    key(h, "shift-tab", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(inspect(h, cx)?["focus"] == "refresh");
    press(h, "home-signal-refresh", false, cx).await?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        frame(h, cx).await?;
        let x = inspect(h, cx)?;
        if x["wire"]["playback"]["state"] == "playing"
            && x["model"]["nodes"].as_array().is_some_and(|v| {
                v.iter().any(|n| {
                    (n["id"] == "signal-crossfeed" || n["id"] == "signal-meter")
                        && n["state"] == "active"
                })
            })
        {
            break;
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "live graph not observed: {}",
            x["model"]
        );
    }
    let live = shot(h, out, "native-dialog-live", cx).await?;
    fs::write(
        out.join("bridge-wire.json"),
        serde_json::to_vec_pretty(&live["wire"])?,
    )?;
    anyhow::ensure!(
        live["model"]["device"].as_str().unwrap().contains("BRIDGE")
            && live["model"]["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["id"] == "signal-eq-disabled" && n["state"] == "disabled")
    );
    press(h, "home-signal-close", false, cx).await?;
    let restored = shot(h, out, "native-card-live", cx).await?;
    anyhow::ensure!(restored["focus"] == "card" && restored["open"] == false);
    key(h, "enter", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(inspect(h, cx)?["open"] == true);
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position: gpui::point(px(12.), px(300.)),
                button: gpui::MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await?;
    let closed = inspect(h, cx)?;
    anyhow::ensure!(closed["open"] == false && closed["focus"] == "card");
    rt.app().playback().pause()?;
    verify()?;
    fs::write(
        out.join("signal-actions.json"),
        serde_json::to_vec_pretty(
            &json!({"mouseOpen":true,"spaceOpen":true,"enterOpen":true,"tabCycle":["refresh","close","refresh"],"escapeReturns":"card","backdropReturns":"card","buttonReturns":"card","refreshReadLiveGraph":true,"backend":live["wire"]["playback"]["outputInfo"]["actualBackend"]}),
        )?,
    )?;
    Ok(())
}
