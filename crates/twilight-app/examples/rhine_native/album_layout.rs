//! The same Album routes and real wheel interactions as the source DOM probe.
use super::*;
use serde_json::{Value, json};
type H = WindowHandle<RhineView>;

fn layout(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx, |v, w, cx| {
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        json!({"mode":format!("{:?}",v.mode),"selected":v.selected_album().map(|a|a.id.clone()),"viewport":[f32::from(w.viewport_size().width),f32::from(w.viewport_size().height)],"theme":v.preferences.theme,"elements":audit.elements,"values":audit.values})
    })
}
fn scroll_value(h: H, cx: &mut AsyncApp) -> Result<f64> {
    Ok(layout(h, cx)?["values"]["rhine-album-scroll"]
        .as_str()
        .context("Album scroll audit")?
        .parse()?)
}
async fn shot(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    name: &str,
    records: &mut Vec<Value>,
) -> Result<()> {
    frame(h, cx).await?;
    cx.update_window(h.into(), |_, w, _| {
        hidden(w)?;
        w.render_to_image()?;
        Ok::<_, anyhow::Error>(())
    })??;
    cx.background_executor()
        .timer(Duration::from_millis(350))
        .await;
    frame(h, cx).await?;
    snap(h, cx, out, name)?;
    let mut state = layout(h, cx)?;
    anyhow::ensure!(state["selected"] == "album-0000", "Album changed: {state}");
    state["name"] = json!(name);
    records.push(state);
    Ok(())
}
async fn scroll(h: H, cx: &mut AsyncApp, delta: f32) -> Result<()> {
    let state = layout(h, cx)?;
    let b = &state["elements"]["rhine-album-viewport"][0];
    let x = b[0].as_f64().context("viewport x")? + b[2].as_f64().unwrap() * 0.5;
    let y = b[1].as_f64().unwrap() + b[3].as_f64().unwrap() * 0.65;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(x as f32), px(y as f32)),
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
pub(super) async fn run(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    let raw = h.update(cx, |_, w, _| {
        twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, 390, 844) })
        .await?;
    frame(h, cx).await?;
    click(h, cx, "rhine-open-album")?;
    let mut records = vec![];
    shot(h, cx, out, "portrait-day-tracks", &mut records).await?;
    // Chromium caps this source wheel movement to its 394px viewport height.
    scroll(h, cx, -394.).await?;
    anyhow::ensure!(scroll_value(h, cx)? > 200., "Tracks wheel did not scroll");
    shot(h, cx, out, "portrait-day-tracks-scroll", &mut records).await?;
    scroll(h, cx, 5000.).await?;
    click(h, cx, "rhine-tab-about")?;
    shot(h, cx, out, "portrait-day-about", &mut records).await?;
    scroll(h, cx, -394.).await?;
    anyhow::ensure!(scroll_value(h, cx)? > 200., "About wheel did not scroll");
    shot(h, cx, out, "portrait-day-about-scroll", &mut records).await?;
    click(h, cx, "rhine-tone-Night")?;
    shot(h, cx, out, "portrait-night-about-scroll", &mut records).await?;
    let saved = scroll_value(h, cx)?;
    click(h, cx, "rhine-open-lyrics")?;
    shot(h, cx, out, "portrait-night-lyrics", &mut records).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.mode)? == ReadingMode::Lyrics,
        "Lyrics did not open"
    );
    click(h, cx, "rhine-back")?;
    shot(h, cx, out, "portrait-night-about-return", &mut records).await?;
    anyhow::ensure!(
        (scroll_value(h, cx)? - saved).abs() < 2.,
        "Album scroll was not restored"
    );
    anyhow::ensure!(
        layout(h, cx)?["values"]["rhine-album-about"] == "true",
        "Album tab was not restored"
    );
    scroll(h, cx, 5000.).await?;
    click(h, cx, "rhine-tab-tracks")?;
    shot(h, cx, out, "portrait-night-tracks", &mut records).await?;
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, 1440, 960) })
        .await?;
    shot(h, cx, out, "desktop-night-tracks", &mut records).await?;
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("escape").unwrap(), cx)
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.mode)? == ReadingMode::Shelf,
        "Escape did not return to shelf"
    );
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Album layout probe played music"
    );
    std::fs::write(
        out.join("album-layout-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"noAudioPlayback":true,"records":records,"checks":{"tracksWheel":true,"aboutWheel":true,"aboutScrollRestored":true,"aboutTabRestored":true,"escapedToShelf":true},"events":events.lock().unwrap().clone()}),
        )?,
    )?;
    Ok(())
}
