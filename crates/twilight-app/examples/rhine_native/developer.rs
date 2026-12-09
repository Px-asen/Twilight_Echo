//! Actual native inputs, persistence and GPU captures for the original lab panels.
use super::*;
use serde_json::{Value, json};
type H = WindowHandle<RhineView>;
type Events = Arc<Mutex<Vec<String>>>;

fn read(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx, |v, _, cx| {
        let mut state: Value = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .values
            .get("rhine-developer")
            .map(|s| serde_json::from_str(s))
            .transpose()?
            .unwrap_or(json!({}));
        state["preferences"] = serde_json::to_value(&v.preferences)?;
        state["effective"] = serde_json::to_value(&v.scene.lighting)?;
        state["cell"] = serde_json::to_value(v.scene.selected)?;
        Ok(state)
    })?
}
fn bounds(cx: &mut AsyncApp, id: &str) -> Result<[f32; 4]> {
    cx.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|v| v.first())
            .copied()
            .with_context(|| format!("missing {id}"))
    })
}
fn pointer(h: H, cx: &mut AsyncApp, kind: &str, x: f32, y: f32) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let position = point(px(x), px(y));
        let event = match kind {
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
        w.dispatch_event(event, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn key(h: H, cx: &mut AsyncApp, key: &'static str, up: bool) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let keystroke = Keystroke::parse(key).unwrap();
        if up {
            w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        } else {
            w.dispatch_keystroke(keystroke, cx);
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn wheel(h: H, cx: &mut AsyncApp, x: f32, y: f32, dy: f32) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(x), px(y)),
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn reveal(h: H, cx: &mut AsyncApp, id: &str, workspace: bool) -> Result<[f32; 4]> {
    for _ in 0..5 {
        let b = bounds(cx, id)?;
        let height = h.update(cx, |_, w, _| f32::from(w.viewport_size().height))?;
        // At 1440x960 the source developer scroll viewport is [160,860].
        // Its bottom action text is y824..839 once fully scrolled; it is
        // genuinely visible and clickable, even though an old 835 cutoff
        // incorrectly kept asking the already-bottomed stack to scroll.
        let page = if workspace {
            Some(bounds(cx, "rhine-settings-page")?)
        } else {
            None
        };
        let min = if let Some(page) = page {
            page[1] + 2.
        } else {
            160.
        };
        let max = if let Some(page) = page {
            page[1] + page[3] - 2.
        } else {
            height - 100.
        };
        if b[1] >= min && b[1] + b[3] <= max {
            return Ok(b);
        }
        let dy = if b[1] < min {
            min - b[1] + 20.
        } else {
            max - b[1] - b[3] - 20.
        };
        wheel(h, cx, if workspace { 900. } else { 180. }, 480., dy)?;
        frame(h, cx).await?;
    }
    anyhow::bail!("control did not scroll into view: {id}")
}
async fn focus_range(
    h: H,
    cx: &mut AsyncApp,
    id: &str,
    value: f32,
    min: f32,
    max: f32,
) -> Result<()> {
    let b = reveal(h, cx, id, false).await?;
    let x = b[0] + 8. + (value - min) / (max - min) * (b[2] - 16.);
    let y = b[1] + b[3] / 2.;
    pointer(h, cx, "down", x, y)?;
    pointer(h, cx, "up", x, y)?;
    frame(h, cx).await
}
async fn shot(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    name: &str,
    records: &mut Vec<Value>,
) -> Result<()> {
    frame(h, cx).await?;
    snap(h, cx, out, name)?;
    let mut value = read(h, cx)?;
    value["name"] = json!(name);
    eprintln!("{value}");
    records.push(value);
    Ok(())
}
async fn settings(h: H, cx: &mut AsyncApp, enable: bool) -> Result<()> {
    click(h, cx, "rhine-settings")?;
    frame(h, cx).await?;
    reveal(h, cx, "rhine-settings-fold-developer", true).await?;
    click(h, cx, "rhine-settings-fold-developer")?;
    frame(h, cx).await?;
    for (id, key) in [
        ("rhine-settings-motionDebug", "motionDebug"),
        ("rhine-settings-developerMode", "developerMode"),
    ] {
        let enabled = read(h, cx)?["preferences"][key].as_bool().unwrap();
        if enabled != enable {
            reveal(h, cx, id, true).await?;
            click(h, cx, id)?;
            frame(h, cx).await?;
        }
    }
    Ok(())
}
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.00001
}

pub(super) async fn run(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Events,
    package: &Path,
) -> Result<()> {
    let mut records = Vec::new();
    let result = async {
        settings(h, cx, true).await?;
        shot(h, cx, out, "settings-enabled", &mut records).await?;
        click(h, cx, "rhine-settings-close")?;
        shot(h, cx, out, "panels-open", &mut records).await?;
        focus_range(h, cx, "rhine-dev-motion", 1., 0.25, 3.).await?;
        key(h, cx, "right", false)?;
        frame(h, cx).await?;
        focus_range(h, cx, "rhine-dev-strength", 1.3, 0., 2.).await?;
        key(h, cx, "right", false)?;
        frame(h, cx).await?;
        focus_range(h, cx, "rhine-dev-day-gain", 11., 0., 20.).await?;
        key(h, cx, "left", false)?;
        shot(h, cx, out, "adjusted", &mut records).await?;
        let state = read(h, cx)?;
        anyhow::ensure!(
            close(state["motionSpeed"].as_f64().unwrap(), 1.05)
                && close(state["effective"]["strength"].as_f64().unwrap(), 1.35)
                && close(state["effective"]["dayGain"].as_f64().unwrap(), 10.9),
            "live key settings {state}"
        );
        let cell = state["cell"].clone();
        for mode in ["area", "hybrid", "baseline", "guided"] {
            let id = format!("rhine-dev-mode-{mode}");
            reveal(h, cx, &id, false).await?;
            click(h, cx, &id)?;
            shot(h, cx, out, &format!("mode-{mode}"), &mut records).await?;
            anyhow::ensure!(
                read(h, cx)?["effective"]["mode"] == mode,
                "GPU mode did not change"
            );
            let disabled = read(h, cx)?["disabled"].clone();
            anyhow::ensure!(
                disabled.as_array().unwrap().len()
                    == if mode == "baseline" {
                        6
                    } else if mode == "guided" {
                        0
                    } else {
                        1
                    },
                "wrong disabled ranges: {disabled}"
            );
        }
        let baseline = image::open(out.join("mode-baseline.png"))?.to_rgb8();
        let area = image::open(out.join("mode-area.png"))?.to_rgb8();
        let delta = (350..850)
            .flat_map(|y| (350..900).map(move |x| (x, y)))
            .map(|(x, y)| {
                baseline
                    .get_pixel(x, y)
                    .0
                    .into_iter()
                    .zip(area.get_pixel(x, y).0)
                    .map(|(a, b)| (a as f64 - b as f64).abs())
                    .sum::<f64>()
            })
            .sum::<f64>()
            / (500. * 550. * 3.);
        anyhow::ensure!(
            delta > 0.02,
            "mode changed controls but not the rendered GPU shelf: {delta}"
        );
        let b = reveal(h, cx, "rhine-dev-compare", false).await?;
        let (x, y) = (b[0] + b[2] / 2., b[1] + b[3] / 2.);
        pointer(h, cx, "down", x, y)?;
        shot(h, cx, out, "compare-held", &mut records).await?;
        let state = read(h, cx)?;
        anyhow::ensure!(
            state["comparing"] == true
                && state["effective"]["mode"] == "baseline"
                && state["preferences"]["lighting"]["mode"] == "guided",
            "compare persisted or did not apply {state}"
        );
        pointer(h, cx, "up", x, y)?;
        frame(h, cx).await?;
        anyhow::ensure!(
            read(h, cx)?["effective"]["mode"] == "guided",
            "compare release"
        );
        key(h, cx, "space", false)?;
        frame(h, cx).await?;
        anyhow::ensure!(
            read(h, cx)?["comparing"] == true,
            "keyboard compare did not hold"
        );
        key(h, cx, "space", true)?;
        frame(h, cx).await?;
        anyhow::ensure!(
            read(h, cx)?["comparing"] == false,
            "keyboard compare did not release"
        );
        key(h, cx, "enter", false)?;
        key(h, cx, "tab", false)?;
        frame(h, cx).await?;
        let blurred = read(h, cx)?;
        anyhow::ensure!(
            blurred["compareFocused"] == false
                && blurred["comparing"] == false
                && blurred["effective"]["mode"] == "guided"
                && blurred["preferences"]["lighting"]["mode"] == "guided",
            "focus loss retained compare: {blurred}"
        );
        for id in ["rhine-dev-lighting-heading", "rhine-dev-motion-heading"] {
            reveal(h, cx, id, false).await?;
            click(h, cx, id)?;
            frame(h, cx).await?;
        }
        shot(h, cx, out, "panels-collapsed", &mut records).await?;
        for id in ["rhine-dev-lighting-close", "rhine-dev-motion-close"] {
            click(h, cx, id)?;
            frame(h, cx).await?;
        }
        let closed = read(h, cx)?;
        anyhow::ensure!(
            closed["preferences"]["developerMode"] == false
                && closed["preferences"]["motionDebug"] == false
                && close(closed["preferences"]["motionSpeed"].as_f64().unwrap(), 1.05),
            "close lost state"
        );
        settings(h, cx, true).await?;
        click(h, cx, "rhine-settings-close")?;
        frame(h, cx).await?;
        for id in ["rhine-dev-lighting-heading", "rhine-dev-motion-heading"] {
            reveal(h, cx, id, false).await?;
            click(h, cx, id)?;
            frame(h, cx).await?;
        }
        wheel(h, cx, 180., 480., 2000.)?;
        shot(h, cx, out, "panels-reopened", &mut records).await?;
        for id in ["rhine-dev-lighting-reset", "rhine-dev-motion-reset"] {
            reveal(h, cx, id, false).await?;
            click(h, cx, id)?;
            frame(h, cx).await?;
        }
        wheel(h, cx, 180., 480., 2000.)?;
        shot(h, cx, out, "panels-reset", &mut records).await?;
        let reset = read(h, cx)?;
        anyhow::ensure!(
            close(reset["motionSpeed"].as_f64().unwrap(), 1.)
                && close(reset["effective"]["strength"].as_f64().unwrap(), 1.3),
            "reset defaults"
        );
        let b = reveal(h, cx, "rhine-dev-strength", false).await?;
        let y = b[1] + b[3] / 2.;
        pointer(h, cx, "down", b[0] + b[2] * 0.25, y)?;
        pointer(h, cx, "move", b[0] + b[2] * 0.75, y)?;
        frame(h, cx).await?;
        let dragging = read(h, cx)?;
        anyhow::ensure!(
            dragging["dragging"] == true
                && dragging["effective"]["strength"].as_f64().unwrap() > 1.4,
            "pointer did not apply GPU value while held"
        );
        pointer(h, cx, "up", b[0] + b[2] * 0.75, y)?;
        frame(h, cx).await?;
        for (id, min, max) in [
            ("rhine-dev-motion", 0.25, 3.),
            ("rhine-dev-strength", 0., 2.),
        ] {
            let current = if id == "rhine-dev-motion" {
                1.
            } else {
                read(h, cx)?["effective"]["strength"].as_f64().unwrap() as f32
            };
            focus_range(h, cx, id, current, min, max).await?;
            key(h, cx, "home", false)?;
            frame(h, cx).await?;
            let s = read(h, cx)?;
            let v = if id == "rhine-dev-motion" {
                s["motionSpeed"].as_f64().unwrap()
            } else {
                s["effective"]["strength"].as_f64().unwrap()
            };
            anyhow::ensure!(close(v, min as f64), "range Home");
            key(h, cx, "end", false)?;
            frame(h, cx).await?;
            let s = read(h, cx)?;
            let v = if id == "rhine-dev-motion" {
                s["motionSpeed"].as_f64().unwrap()
            } else {
                s["effective"]["strength"].as_f64().unwrap()
            };
            anyhow::ensure!(close(v, max as f64), "range End");
        }
        for id in ["rhine-dev-lighting-reset", "rhine-dev-motion-reset"] {
            reveal(h, cx, id, false).await?;
            click(h, cx, id)?;
            frame(h, cx).await?;
        }
        // A new preference decode is the production restart path, after real inputs.
        focus_range(h, cx, "rhine-dev-motion", 1., 0.25, 3.).await?;
        key(h, cx, "right", false)?;
        frame(h, cx).await?;
        focus_range(h, cx, "rhine-dev-width", 1.35, 0.6, 2.5).await?;
        key(h, cx, "right", false)?;
        frame(h, cx).await?;
        h.update(cx, |v, _, cx| {
            let stored = v.preferences.merge_experience(&json!({}));
            let prefs = RhinePreferences::from_experience(&stored);
            let (albums, genres, revision, playback, covers, selected) = (
                v.albums.clone(),
                v.genres.clone(),
                v.revision,
                v.playback.clone(),
                v.scene.covers.clone(),
                v.scene.selected_covers.clone(),
            );
            *v = RhineView::new(package.to_owned(), prefs, cx);
            v.replace_catalog(albums, revision, cx);
            v.set_genres(genres, cx);
            v.set_playback(playback, cx);
            v.scene.covers = covers;
            v.scene.selected_covers = selected;
            cx.notify();
        })?;
        frame(h, cx).await?;
        wheel(h, cx, 180., 480., 2000.)?;
        shot(h, cx, out, "panels-reloaded", &mut records).await?;
        let reloaded = read(h, cx)?;
        anyhow::ensure!(
            close(reloaded["motionSpeed"].as_f64().unwrap(), 1.05)
                && close(reloaded["effective"]["width"].as_f64().unwrap(), 1.4),
            "reload lost exact settings"
        );
        anyhow::ensure!(
            reloaded["cell"] == cell,
            "developer input leaked into shelf navigation"
        );
        click(h, cx, "rhine-tone-Night")?;
        shot(h, cx, out, "panels-night", &mut records).await?;
        let raw = h.update(cx, |_, w, _| {
            twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize
        })?;
        cx.background_executor()
            .spawn(async move { resize_hidden(raw, 390, 844) })
            .await?;
        shot(h, cx, out, "panels-night-portrait", &mut records).await?;
        let narrow = read(h, cx)?;
        anyhow::ensure!(
            narrow["lightingExpanded"] == false,
            "narrow panel must initially collapse"
        );
        cx.background_executor()
            .spawn(async move { resize_hidden(raw, 1440, 960) })
            .await?;
        frame(h, cx).await?;
        click(h, cx, "rhine-settings")?;
        frame(h, cx).await?;
        reveal(h, cx, "rhine-settings-reduced", true).await?;
        click(h, cx, "rhine-settings-reduced")?;
        click(h, cx, "rhine-settings-close")?;
        frame(h, cx).await?;
        frame(h, cx).await?;
        reveal(h, cx, "rhine-dev-replay", false).await?;
        click(h, cx, "rhine-dev-replay")?;
        frame(h, cx).await?;
        anyhow::ensure!(
            h.update(cx, |v, _, _| v.scene.intro.is_some())?,
            "replay did not enter actual 3D sequence"
        );
        shot(h, cx, out, "scene-replay", &mut records).await?;
        click(h, cx, "rhine-opening-skip")?;
        for _ in 0..6 {
            frame(h, cx).await?;
        }
        anyhow::ensure!(
            h.update(cx, |v, _, _| v.scene.intro.is_none())?,
            "scene replay did not finish after skip"
        );
        shot(h, cx, out, "scene-replay-finished", &mut records).await?;
        anyhow::ensure!(
            events
                .lock()
                .unwrap()
                .iter()
                .any(|e| e.starts_with("SavePreferences")),
            "no host preference write"
        );
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(e) = &result {
        let _ = snap(h, cx, out, "failure");
        std::fs::write(out.join("failure.txt"), format!("{e:#}"))?;
    }
    std::fs::write(
        out.join("developer-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":result.is_ok(),"hidden":true,"noAudioPlayback":true,"sourceVersion":"0.2.9","records":records}),
        )?,
    )?;
    result
}
