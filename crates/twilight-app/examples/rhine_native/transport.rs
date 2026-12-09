//! Same keyboard/drag gestures as the pinned original transport fixture.
use super::*;
use serde_json::{Value, json};

type H = WindowHandle<RhineView>;
type Events = Arc<Mutex<Vec<String>>>;

fn read(cx: &mut AsyncApp, events: &Events) -> Result<Value> {
    cx.update(|cx| {
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let mut state: Value = serde_json::from_str(
            audit
                .values
                .get("rhine-transport")
                .context("reader transport state")?,
        )?;
        state["bounds"] = json!(
            audit
                .elements
                .get("rhine-progress")
                .and_then(|v| v.first())
                .context("reader range bounds")?
        );
        state["seeks"] = json!(
            events
                .lock()
                .unwrap()
                .iter()
                .filter(|e| e.starts_with("Seek {"))
                .map(|e| {
                    e.split("seconds: ")
                        .nth(1)
                        .and_then(|tail| tail.strip_suffix(" }"))
                        .and_then(|value| value.parse::<f64>().ok())
                        .context("seek event value")
                })
                .collect::<Result<Vec<_>>>()?
        );
        Ok(state)
    })
}
fn key(h: H, cx: &mut AsyncApp, value: &'static str) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_keystroke(Keystroke::parse(value).unwrap(), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn pointer(h: H, cx: &mut AsyncApp, kind: &str, x: f32, y: f32) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let position = point(px(x.round()), px(y.round()));
        let input = match kind {
            "down" => PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            "up" => PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            _ => PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
        };
        w.dispatch_event(input, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn push(h: H, cx: &mut AsyncApp, position: f64, duration: f64) -> Result<()> {
    h.update(cx, |v, _, cx| {
        let mut playback = v.playback.clone();
        let clock = playback.clock.as_mut().unwrap();
        clock.position = position;
        clock.duration = duration;
        v.set_playback(playback, cx);
    })?;
    Ok(())
}
async fn reset(h: H, cx: &mut AsyncApp, events: &Events, position: f64) -> Result<()> {
    cx.background_executor()
        .timer(Duration::from_millis(750))
        .await;
    push(h, cx, position, 240.)?;
    events.lock().unwrap().clear();
    frame(h, cx).await
}
fn record(
    cx: &mut AsyncApp,
    events: &Events,
    records: &mut Vec<Value>,
    theme: &str,
    label: &str,
) -> Result<Value> {
    let mut state = read(cx, events)?;
    state["theme"] = json!(theme);
    state["label"] = json!(label);
    eprintln!("{state}");
    records.push(state.clone());
    Ok(state)
}

pub(super) async fn run(h: H, cx: &mut AsyncApp, out: &Path, events: &Events) -> Result<()> {
    let mut records = Vec::new();
    let result = async {
        click(h, cx, "rhine-open-lyrics")?;
        frame(h, cx).await?;
        // Hidden windows allocate the custom surface on the first readback.
        // Present that real GPU frame, then let the authored 0.24s cover reveal
        // finish before comparing the settled keyboard state with Electron.
        cx.update_window(h.into(), |_, w, _| {
            hidden(w)?;
            w.render_to_image()?;
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(Duration::from_millis(300))
            .await;
        frame(h, cx).await?;
        for (theme, theme_button) in [("day", "rhine-tone-Day"), ("night", "rhine-tone-Night")] {
            click(h, cx, theme_button)?;
            reset(h, cx, events, 13.).await?;
            let initial = read(cx, events)?;
            let b = initial["bounds"].as_array().context("range bounds")?;
            let [left, top, width, height] =
                std::array::from_fn::<_, 4, _>(|i| b[i].as_f64().unwrap() as f32);
            let y = top + height / 2.;
            let thumb = left + 8. + 13. / 240. * (width - 16.);
            pointer(h, cx, "move", thumb + 3., y)?;
            pointer(h, cx, "down", thumb + 3., y)?;
            pointer(h, cx, "up", thumb + 3., y)?;
            frame(h, cx).await?;
            anyhow::ensure!(
                read(cx, events)?["focused"] == true,
                "range did not take keyboard focus"
            );
            key(h, cx, "tab")?;
            frame(h, cx).await?;
            anyhow::ensure!(
                read(cx, events)?["focused"] == false,
                "Tab did not leave range"
            );
            key(h, cx, "shift-tab")?;
            frame(h, cx).await?;
            anyhow::ensure!(
                read(cx, events)?["focused"] == true,
                "Shift-Tab did not return to range"
            );
            snap(h, cx, out, &format!("{theme}-focused"))?;
            for (name, expected) in [
                ("right", 13.01),
                ("left", 12.99),
                ("up", 13.01),
                ("down", 12.99),
                ("home", 0.),
                ("end", 240.),
                ("pageup", 37.),
                ("pagedown", 0.),
            ] {
                reset(h, cx, events, 13.).await?;
                key(h, cx, name)?;
                frame(h, cx).await?;
                let state = record(cx, events, &mut records, theme, &format!("key-{name}"))?;
                anyhow::ensure!(
                    state["value"] == json!(expected) && state["seeks"] == json!([expected]),
                    "keyboard {name}: {state}"
                );
            }
            reset(h, cx, events, 240.).await?;
            key(h, cx, "right")?;
            frame(h, cx).await?;
            anyhow::ensure!(
                record(cx, events, &mut records, theme, "clamped-end")?["seeks"] == json!([]),
                "clamped key sent duplicate seek"
            );
            reset(h, cx, events, 13.).await?;
            let x1 = left + width * 0.25;
            let x2 = left + width * 0.75;
            pointer(h, cx, "move", x1, y)?;
            pointer(h, cx, "down", x1, y)?;
            frame(h, cx).await?;
            let start = record(cx, events, &mut records, theme, "held-start")?;
            anyhow::ensure!(
                start["hot"] == json!([3]) && start["seeks"] == json!([]),
                "track press must only preview: {start}"
            );
            pointer(h, cx, "move", x2, y)?;
            frame(h, cx).await?;
            let held = record(cx, events, &mut records, theme, "held-moved")?;
            let value = held["value"].as_f64().unwrap();
            anyhow::ensure!(
                value > 170.
                    && value < 190.
                    && held["hot"] == json!([3])
                    && held["seeks"] == json!([]),
                "drag must keep current lyrics: {held}"
            );
            snap(h, cx, out, &format!("{theme}-held"))?;
            push(h, cx, 18., 240.)?;
            frame(h, cx).await?;
            let pushed = record(cx, events, &mut records, theme, "held-host-push")?;
            anyhow::ensure!(
                pushed["value"] == held["value"] && pushed["hot"] == json!([4]),
                "host clock must update lyrics while range stays held: {pushed}"
            );
            snap(h, cx, out, &format!("{theme}-held-host-push"))?;
            pointer(h, cx, "up", x2, y)?;
            frame(h, cx).await?;
            let committed = record(cx, events, &mut records, theme, "committed")?;
            anyhow::ensure!(
                committed["seeks"] == json!([value]) && committed["following"] == true,
                "release must commit once: {committed}"
            );
            push(h, cx, 18., 240.)?;
            frame(h, cx).await?;
            anyhow::ensure!(
                record(cx, events, &mut records, theme, "committed-late-push")?["value"]
                    == json!(value),
                "late host sample overwrote seek"
            );
            snap(h, cx, out, &format!("{theme}-committed"))?;
            reset(h, cx, events, 13.).await?;
            pointer(h, cx, "move", thumb + 3., y)?;
            pointer(h, cx, "down", thumb + 3., y)?;
            frame(h, cx).await?;
            anyhow::ensure!(
                record(cx, events, &mut records, theme, "thumb-grab")?["value"] == json!(13.),
                "grabbing thumb moved value"
            );
            pointer(h, cx, "up", thumb + 3., y)?;
            frame(h, cx).await?;
            anyhow::ensure!(
                record(cx, events, &mut records, theme, "thumb-unchanged")?["seeks"] == json!([]),
                "unchanged drag sent seek"
            );
            push(h, cx, 13., 0.)?;
            frame(h, cx).await?;
            let disabled = record(cx, events, &mut records, theme, "disabled")?;
            anyhow::ensure!(
                disabled["disabled"] == true,
                "zero-duration range must disable"
            );
            key(h, cx, "right")?;
            pointer(h, cx, "down", x2, y)?;
            pointer(h, cx, "up", x2, y)?;
            frame(h, cx).await?;
            anyhow::ensure!(
                read(cx, events)?["seeks"] == json!([]),
                "disabled range sent seek"
            );
            snap(h, cx, out, &format!("{theme}-disabled"))?;
        }
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(error) = &result {
        let _ = snap(h, cx, out, "failure");
        std::fs::write(out.join("failure.txt"), format!("{error:#}"))?;
    }
    std::fs::write(
        out.join("transport-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":result.is_ok(),"hidden":true,"noAudioPlayback":true,"sourceVersion":"0.2.9","records":records}),
        )?,
    )?;
    result
}
