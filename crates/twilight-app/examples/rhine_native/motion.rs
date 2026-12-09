//! Actual hidden-window frames for text wheels, reversal, fallback and Album ink.
use super::*;
use serde_json::{Value, json};
type H = WindowHandle<RhineView>;
fn state(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx,|v,w,cx|{
    let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
    let values=a.values.iter().filter(|(k,_)|k.starts_with("rhine-")&&(k.ends_with("-motion")||k.as_str()=="rhine-redaction"||k.as_str()=="rhine-title-state")).map(|(k,v)|(k.clone(),serde_json::from_str::<Value>(v).unwrap_or(json!(v)))).collect::<serde_json::Map<_,_>>();
    json!({"selected":v.selected_album().map(|a|a.id.clone()),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"mode":format!("{:?}",v.mode),"values":values,"elements":a.elements})
})
}
fn key(h: H, cx: &mut AsyncApp, key: &'static str) -> Result<()> {
    h.update(cx, |v, w, cx| w.focus(&v.focus_handle(cx), cx))?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        w.refresh();
        w.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn resize(h: H, cx: &mut AsyncApp, width: i32, height: i32) -> Result<()> {
    let raw = h.update(cx, |_, w, _| {
        twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, width, height) })
        .await?;
    frame(h, cx).await
}
fn capture(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    name: &str,
    records: &mut Vec<Value>,
) -> Result<()> {
    snap_sample(h, cx, out, name, false)?;
    let mut s = state(h, cx)?;
    s["name"] = json!(name);
    records.push(s);
    Ok(())
}
async fn step(h: H, cx: &mut AsyncApp, wait: u64) -> Result<()> {
    cx.background_executor()
        .timer(Duration::from_millis(wait))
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
pub(super) async fn layout(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    click(h, cx, "rhine-tone-Day")?;
    frame(h, cx).await?;
    for _ in 0..9 {
        key(h, cx, "down")?;
        frame(h, cx).await?;
    }
    anyhow::ensure!(
        state(h, cx)?["selected"] == "album-0009",
        "Initial row mismatch"
    );
    let mut records = Vec::new();
    capture(h, cx, out, "row-settled", &mut records)?;
    for _ in 0..2 {
        key(h, cx, "up")?;
        frame(h, cx).await?;
    }
    for (name, width, height, number_size) in [
        ("portrait-inline-restored", 390, 844, 34.),
        ("narrow-wrapped-artist", 700, 390, 34.),
        ("compact-fields", 1100, 700, 42.),
        ("large-fields", 1800, 1100, 65.),
    ] {
        resize(h, cx, width, height).await?;
        capture(h, cx, out, name, &mut records)?;
        let s = state(h, cx)?;
        anyhow::ensure!(
            s["values"]["rhine-selection-number-motion"]["height"] == number_size,
            "Number breakpoint mismatch"
        );
        anyhow::ensure!(
            s["values"]["rhine-selection-artist-motion"]["wrapped"] == (width != 390),
            "Artist fallback mismatch"
        );
    }
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Layout probe played audio"
    );
    std::fs::write(
        out.join("motion-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"records":records,"checks":{"fieldLayout":true,"responsiveNumberSizes":true,"artistFallback":true,"noAudioPlayback":true}}),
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
    click(h, cx, "rhine-tone-Day")?;
    frame(h, cx).await?;
    for _ in 0..8 {
        key(h, cx, "down")?;
        frame(h, cx).await?;
    }
    anyhow::ensure!(
        state(h, cx)?["selected"] == "album-0008",
        "Initial row mismatch"
    );
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = false;
        cx.notify();
    })?;
    frame(h, cx).await?;
    let mut records = Vec::new();
    let mut sequence = Vec::new();
    let clock = std::time::Instant::now();
    for (index, (value, wait)) in [("down", 0), ("down", 100), ("up", 80)]
        .into_iter()
        .enumerate()
    {
        if wait > 0 {
            step(h, cx, wait).await?;
        }
        key(h, cx, value)?;
        sequence.push(json!({"index":index,"key":value,"atMs":clock.elapsed().as_secs_f64()*1000.,"state":state(h,cx)?}));
    }
    step(h, cx, 55).await?;
    capture(h, cx, out, "row-interrupted", &mut records)?;
    step(h, cx, 500).await?;
    capture(h, cx, out, "row-settled", &mut records)?;
    anyhow::ensure!(
        state(h, cx)?["selected"] == "album-0009",
        "Wrong wrap/reverse destination"
    );
    let mut lane = Vec::new();
    let clock = std::time::Instant::now();
    key(h, cx, "right")?;
    lane.push(
        json!({"key":"right","atMs":clock.elapsed().as_secs_f64()*1000.,"state":state(h,cx)?}),
    );
    step(h, cx, 120).await?;
    key(h, cx, "left")?;
    lane.push(
        json!({"key":"left","atMs":clock.elapsed().as_secs_f64()*1000.,"state":state(h,cx)?}),
    );
    step(h, cx, 55).await?;
    capture(h, cx, out, "lane-interrupted", &mut records)?;
    step(h, cx, 500).await?;
    capture(h, cx, out, "lane-settled", &mut records)?;
    anyhow::ensure!(
        state(h, cx)?["selected"] == "album-0009",
        "Wrong lane reversal destination"
    );
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = true;
        cx.notify();
    })?;
    for _ in 0..2 {
        key(h, cx, "up")?;
        frame(h, cx).await?;
    }
    anyhow::ensure!(
        state(h, cx)?["selected"] == "album-0007",
        "Long artist selection mismatch"
    );
    resize(h, cx, 390, 844).await?;
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = false;
        cx.notify();
    })?;
    frame(h, cx).await?;
    capture(h, cx, out, "portrait-inline-artist", &mut records)?;
    anyhow::ensure!(
        state(h, cx)?["values"]["rhine-selection-artist-motion"]["wrapped"] == false,
        "Artist should fit portrait line"
    );
    resize(h, cx, 700, 390).await?;
    capture(h, cx, out, "narrow-wrapped-artist", &mut records)?;
    anyhow::ensure!(
        state(h, cx)?["values"]["rhine-selection-artist-motion"]["wrapped"] == true,
        "Artist must wrap in narrow callout"
    );
    resize(h, cx, 390, 844).await?;
    capture(h, cx, out, "portrait-inline-restored", &mut records)?;
    click(h, cx, "rhine-open-album")?;
    let mut redaction = Vec::new();
    let mut held = false;
    let mut moving = false;
    for _ in 0..140 {
        step(h, cx, 25).await?;
        let s = state(h, cx)?;
        let r = &s["values"]["rhine-redaction"];
        let p = r["progress"].as_f64().unwrap_or(1.);
        let active = r["active"] == true;
        redaction.push(s.clone());
        if active && !held {
            capture(h, cx, out, "album-redaction-held", &mut records)?;
            held = true;
        }
        if active && p > 0.3 && p < 0.75 && !moving {
            capture(h, cx, out, "album-redaction-moving", &mut records)?;
            moving = true;
            resize(h, cx, 430, 844).await?;
            capture(h, cx, out, "album-redaction-resize", &mut records)?;
        }
        if !active && held {
            break;
        }
    }
    anyhow::ensure!(held && moving, "No actual Album hold/reveal rendered");
    capture(h, cx, out, "album-redaction-clear", &mut records)?;
    anyhow::ensure!(
        state(h, cx)?["values"]["rhine-redaction"]["active"] == false,
        "Redaction did not complete"
    );
    click(h, cx, "rhine-tab-about")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state(h, cx)?["values"]["rhine-redaction"]["active"] == false,
        "Tab restarted redaction"
    );
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = true;
        cx.notify();
    })?;
    click(h, cx, "rhine-open-album")?;
    frame(h, cx).await?;
    capture(h, cx, out, "album-reduced-clear", &mut records)?;
    anyhow::ensure!(
        state(h, cx)?["values"]["rhine-redaction"]["active"] == false,
        "Reduced redaction remained"
    );
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Motion probe played audio"
    );
    anyhow::ensure!(
        sequence
            .iter()
            .any(|s| s["state"]["values"]["rhine-selection-number-motion"]["moving"] == true),
        "No rolling number frame"
    );
    let times = sequence
        .iter()
        .map(|s| s["atMs"].as_f64().unwrap())
        .collect::<Vec<_>>();
    anyhow::ensure!(
        times.windows(2).all(|p| p[1] - p[0] < 460.),
        "Native rapid input interval exceeded460ms: {times:?}"
    );
    let lane_gap = lane[1]["atMs"].as_f64().unwrap() - lane[0]["atMs"].as_f64().unwrap();
    anyhow::ensure!(
        (60.0..460.0).contains(&lane_gap),
        "Native lane input interval missed distinct frames inside 460ms: {lane_gap}"
    );
    anyhow::ensure!(
        lane.iter()
            .any(|s| s["state"]["values"]["rhine-genre-index-motion"]["moving"] == true),
        "No lane rolling frame"
    );
    std::fs::write(
        out.join("motion-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"records":records,"sequence":sequence,"lane":lane,"redaction":redaction,"checks":{"rowWrapReverse":true,"laneReverse":true,"artistFallback":true,"redactionRevealResize":true,"tabClears":true,"reducedClears":true,"noAudioPlayback":true}}),
        )?,
    )?;
    Ok(())
}
