//! Hidden, in-process input verification of the complete current-track reveal.
use super::*;
use serde_json::{Value, json};
type H = WindowHandle<RhineView>;

fn state(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx, |v,w,cx| {
        let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
        json!({"selected":v.selected_album().map(|a|a.id.clone()),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"locate":a.values.get("rhine-locate").and_then(|v|serde_json::from_str::<Value>(v).ok()),"scroll":a.values.get("rhine-album-scroll").and_then(|s|s.parse::<f32>().ok()),"elements":a.elements})
    })
}
async fn step(h: H, cx: &mut AsyncApp, millis: u64) -> Result<()> {
    cx.background_executor()
        .timer(Duration::from_millis(millis))
        .await;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.simulate_next_frame(cx);
        w.refresh();
        w.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn shot(h: H, cx: &mut AsyncApp, out: &Path, name: &str, records: &mut Vec<Value>) -> Result<()> {
    snap_sample(h, cx, out, name, false)?;
    let mut s = state(h, cx)?;
    s["name"] = json!(name);
    records.push(s);
    Ok(())
}
async fn resize(h: H, cx: &mut AsyncApp, width: i32, height: i32) -> Result<()> {
    let raw = h.update(cx, |_, w, _| {
        twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, width, height) })
        .await?;
    step(h, cx, 35).await
}
fn input(h: H, cx: &mut AsyncApp, kind: &str) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let b = a.elements["rhine-album-viewport"][0];
        let p = point(px(b[0] + b[2] - 6.), px(b[1] + b[3] * 0.6));
        match kind {
            "wheel" => {
                w.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: p,
                        delta: ScrollDelta::Pixels(point(px(0.), px(-5.))),
                        ..Default::default()
                    }),
                    cx,
                );
            }
            "top" => {
                w.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: p,
                        delta: ScrollDelta::Pixels(point(px(0.), px(10000.))),
                        ..Default::default()
                    }),
                    cx,
                );
            }
            "pointer" => {
                w.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: p,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                w.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: p,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            }
            "touch" => {
                w.dispatch_event(
                    PlatformInput::Touch(TouchEvent {
                        id: TouchId(108),
                        phase: TouchPhase::Started,
                        position: p,
                        ..Default::default()
                    }),
                    cx,
                );
                w.dispatch_event(
                    PlatformInput::Touch(TouchEvent {
                        id: TouchId(108),
                        phase: TouchPhase::Cancelled,
                        position: p,
                        ..Default::default()
                    }),
                    cx,
                );
            }
            "key" => {
                w.dispatch_keystroke(Keystroke::parse("shift-a").unwrap(), cx);
            }
            _ => unreachable!(),
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn begin(h: H, cx: &mut AsyncApp) -> Result<()> {
    input(h, cx, "top")?;
    step(h, cx, 30).await?;
    click(h, cx, "rhine-current")?;
    step(h, cx, 15).await?;
    step(h, cx, 15).await
}
fn number(s: &Value, key: &str) -> f64 {
    s["locate"][key].as_f64().unwrap_or_default()
}
pub(super) async fn key_focus(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    h.update(cx, |v, _, cx| {
        let track = v.albums[0].tracks[24].clone();
        let mut playback = v.playback.clone();
        playback.current = Some(track.clone());
        playback.clock.as_mut().unwrap().track_id = track.id;
        v.set_playback(playback, cx);
        v.open_album(cx);
        v.preferences.reduced = false;
    })?;
    frame(h, cx).await?;
    begin(h, cx).await?;
    let clock = std::time::Instant::now();
    while state(h, cx)?["locate"]["phase"] != "Highlight" && clock.elapsed().as_secs_f32() < 2. {
        step(h, cx, 20).await?;
    }
    let before = state(h, cx)?;
    anyhow::ensure!(
        before["locate"]["focused"] == true,
        "Locate did not focus the row"
    );
    input(h, cx, "key")?;
    step(h, cx, 30).await?;
    let stopped = state(h, cx)?;
    step(h, cx, 850).await?;
    let mut records = Vec::new();
    shot(h, cx, out, "cancel-key-focused", &mut records)?;
    let after = records.last().unwrap();
    anyhow::ensure!(
        after["locate"]["phase"] == "Done" && after["locate"]["focused"] == true,
        "Key did not cancel while preserving row focus"
    );
    anyhow::ensure!(
        after["elements"]["rhine-album-content"][29][3]
            == before["elements"]["rhine-album-content"][29][3],
        "Keyboard focus changed row height"
    );
    anyhow::ensure!(
        after["scroll"] == stopped["scroll"],
        "Scroll moved after keyboard cancellation"
    );
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Focus probe played audio"
    );
    std::fs::write(
        out.join("locate-key-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"before":before,"stopped":stopped,"records":records,"checks":{"keyCancelsHighlight":true,"focusPreserved":true,"rowHeightPreserved":true,"scrollStopped":true,"noAudioPlayback":true}}),
        )?,
    )?;
    Ok(())
}
pub(super) async fn run(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    h.update(cx, |v, _, cx| {
        let track = v.albums[0].tracks[24].clone();
        let mut playback = v.playback.clone();
        playback.current = Some(track.clone());
        playback.clock.as_mut().unwrap().track_id = track.id;
        v.set_playback(playback, cx);
        v.open_album(cx);
    })?;
    frame(h, cx).await?;
    let mut records = Vec::new();
    let mut traces = Vec::new();
    click(h, cx, "rhine-current")?;
    step(h, cx, 30).await?;
    step(h, cx, 30).await?;
    shot(h, cx, out, "reduced-highlight", &mut records)?;
    let s = state(h, cx)?;
    anyhow::ensure!(
        s["locate"]["phase"] == "Highlight"
            && s["locate"]["focused"] == true
            && number(&s, "opacity") == 1.,
        "Reduced reveal did not highlight/focus"
    );
    let target = number(&s, "target");
    anyhow::ensure!(
        (s["scroll"].as_f64().unwrap() - target).abs() < 1.,
        "Reduced scroll missed target"
    );
    // Full row bounds are scroll children; the earlier five are header/title/artist/facts/tabs.
    let row = &s["elements"]["rhine-album-content"][29];
    let vp = &s["elements"]["rhine-album-viewport"][0];
    let tabs = &s["elements"]["rhine-album-tabs"][0];
    let center = row[1].as_f64().unwrap() + row[3].as_f64().unwrap() * 0.5;
    let expected =
        vp[1].as_f64().unwrap() + (vp[3].as_f64().unwrap() + tabs[3].as_f64().unwrap()) * 0.5;
    anyhow::ensure!(
        (center - expected).abs() < 1.,
        "Sticky-aware center differs: {center} / {expected}"
    );
    step(h, cx, 1150).await?;
    shot(h, cx, out, "reduced-clear", &mut records)?;
    anyhow::ensure!(
        state(h, cx)?["locate"]["phase"] == "Done",
        "Reduced highlight did not expire"
    );
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = false;
        cx.notify();
    })?;
    begin(h, cx).await?;
    let clock = std::time::Instant::now();
    let mut trace = Vec::new();
    let (mut moving, mut first, mut second) = (false, false, false);
    while clock.elapsed().as_secs_f32() < 3.3 {
        step(h, cx, 20).await?;
        let s = state(h, cx)?;
        if !moving && s["locate"]["phase"] == "Scroll" && s["scroll"].as_f64().unwrap() > 1. {
            shot(h, cx, out, "scroll-moving", &mut records)?;
            moving = true;
        }
        if s["locate"]["phase"] == "Highlight" && number(&s, "opacity") > 0.8 {
            if !first && number(&s, "elapsed") < 1. {
                shot(h, cx, out, "pulse-first", &mut records)?;
                first = true;
            }
            if !second && number(&s, "elapsed") >= 1. {
                shot(h, cx, out, "pulse-second", &mut records)?;
                second = true;
            }
        }
        trace.push(s);
    }
    anyhow::ensure!(
        moving && first && second,
        "Missing actual scrolling or pulse frames"
    );
    anyhow::ensure!(
        state(h, cx)?["locate"]["phase"] == "Done",
        "Animated highlight did not finish"
    );
    shot(h, cx, out, "animated-clear", &mut records)?;
    traces.push(json!({"name":"animated","samples":trace}));
    for kind in ["wheel", "pointer", "touch", "key", "resize"] {
        begin(h, cx).await?;
        step(h, cx, 90).await?;
        if kind == "resize" {
            resize(h, cx, 1400, 960).await?;
        } else {
            if kind == "key" {
                // During scrolling focus is still on the header, so focus the
                // reader's row through the already created focus target first.
                let clock = std::time::Instant::now();
                while state(h, cx)?["locate"]["phase"] == "Scroll"
                    && clock.elapsed().as_secs_f32() < 1.5
                {
                    step(h, cx, 20).await?;
                }
            }
            input(h, cx, kind)?;
            step(h, cx, 20).await?;
        }
        let stop = state(h, cx)?;
        step(h, cx, 850).await?;
        let after = state(h, cx)?;
        anyhow::ensure!(
            after["locate"]["phase"] == "Done" && number(&after, "opacity") == 0.,
            "{kind} did not cancel"
        );
        anyhow::ensure!(
            (after["scroll"].as_f64().unwrap() - stop["scroll"].as_f64().unwrap()).abs() < 1.,
            "{kind} scroll continued after cancel"
        );
        shot(h, cx, out, &format!("cancel-{kind}"), &mut records)?;
        if kind == "resize" {
            resize(h, cx, 1440, 960).await?;
        }
    }
    resize(h, cx, 390, 844).await?;
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = true;
        cx.notify();
    })?;
    begin(h, cx).await?;
    step(h, cx, 50).await?;
    shot(h, cx, out, "portrait-highlight", &mut records)?;
    let s = state(h, cx)?;
    anyhow::ensure!(
        s["locate"]["phase"] == "Highlight" && s["locate"]["focused"] == true,
        "Portrait locate failed"
    );
    let row = &s["elements"]["rhine-album-content"][29];
    let vp = &s["elements"]["rhine-album-viewport"][0];
    let tabs = &s["elements"]["rhine-album-tabs"][0];
    anyhow::ensure!(
        (row[1].as_f64().unwrap() + row[3].as_f64().unwrap() * 0.5
            - vp[1].as_f64().unwrap()
            - (vp[3].as_f64().unwrap() + tabs[3].as_f64().unwrap()) * 0.5)
            .abs()
            < 1.,
        "Portrait sticky center differs"
    );
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Probe requested playback"
    );
    std::fs::write(
        out.join("locate-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"records":records,"traces":traces,"checks":{"stickyCenter":true,"focus":true,"twoPulses":true,"reducedTimeout":true,"wheelPointerTouchKeyResizeCancel":true,"noAudioPlayback":true}}),
        )?,
    )?;
    Ok(())
}
