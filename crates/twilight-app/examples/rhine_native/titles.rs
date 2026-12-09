//! Source-matched title grammar, real key navigation, resize, and interrupted reels.
use super::*;
use serde_json::{Value, json};
type H = WindowHandle<RhineView>;
fn state(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx,|v,w,cx| {
        let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let title:Value=serde_json::from_str(audit.values.get("rhine-title-state").context("No rendered title state")?)?;
        Ok(json!({"selected":v.selected_album().map(|a|a.id.clone()),"fullTitle":v.selected_album().map(|a|a.title.clone()),"mode":format!("{:?}",v.mode),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"title":title,"elements":audit.elements,"albumMain":audit.values.get("rhine-album-title-main-layout"),"albumTranslation":audit.values.get("rhine-album-title-translation-layout")}))
    })?
}
fn key(h: H, cx: &mut AsyncApp, key: &'static str) -> Result<()> {
    h.update(cx, |v, w, cx| {
        w.focus(&v.focus_handle(cx), cx);
    })?;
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
async fn shot(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    name: &str,
    records: &mut Vec<Value>,
) -> Result<()> {
    frame(h, cx).await?;
    snap(h, cx, out, name)?;
    let mut s = state(h, cx)?;
    s["name"] = json!(name);
    records.push(s);
    Ok(())
}
fn identity(h: H, cx: &mut AsyncApp, index: usize) -> Result<Value> {
    let s = state(h, cx)?;
    anyhow::ensure!(
        s["selected"] == format!("album-{index:04}"),
        "Selection mismatch: {s}"
    );
    anyhow::ensure!(
        s["title"]["title"] == s["fullTitle"],
        "Accessible media title lost: {s}"
    );
    Ok(s)
}
/// Recheck the five resized layouts and three headings affected by the
/// consumer's Demibold face. Grammar and motion retain the full-run receipt.
pub(super) async fn layout(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    click(h, cx, "rhine-tone-Day")?;
    frame(h, cx).await?;
    let mut records = Vec::new();
    shot(h, cx, out, "desktop-bilingual-shelf", &mut records).await?;
    click(h, cx, "rhine-open-album")?;
    shot(h, cx, out, "desktop-bilingual-album", &mut records).await?;
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    let mut selected = 0;
    for (name, target, width, height) in [
        ("desktop-title-7", 7, 1440, 960),
        ("desktop-title-9", 9, 1440, 960),
        ("portrait-long-bilingual-shelf", 7, 390, 844),
        ("short-long-title", 9, 700, 390),
        ("compact-graphemes", 8, 1100, 700),
    ] {
        resize(h, cx, width, height).await?;
        while selected != target {
            key(h, cx, if selected < target { "down" } else { "up" })?;
            selected = if selected < target {
                selected + 1
            } else {
                selected - 1
            };
            frame(h, cx).await?;
        }
        identity(h, cx, target)?;
        shot(h, cx, out, name, &mut records).await?;
        if name == "portrait-long-bilingual-shelf" {
            click(h, cx, "rhine-open-album")?;
            shot(h, cx, out, "portrait-long-bilingual-album", &mut records).await?;
            key(h, cx, "escape")?;
            frame(h, cx).await?;
        }
    }
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Title layout probe played audio"
    );
    std::fs::write(
        out.join("title-receipt.json"),
        serde_json::to_vec_pretty(&json!({
            "passed":true,"hidden":true,"records":records,
            "checks":{"keyboardNextPrevious":true,"titleIdentity":true,"currentViewport":true,"noAudioPlayback":true}
        }))?,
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
    let mut records = Vec::new();
    let mut grammar = Vec::new();
    identity(h, cx, 0)?;
    shot(h, cx, out, "desktop-bilingual-shelf", &mut records).await?;
    click(h, cx, "rhine-open-album")?;
    shot(h, cx, out, "desktop-bilingual-album", &mut records).await?;
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    for i in 0..12 {
        if i > 0 {
            key(h, cx, "down")?;
            frame(h, cx).await?;
        }
        let s = identity(h, cx, i)?;
        let translated = matches!(i, 0 | 1 | 6 | 7 | 8 | 11);
        anyhow::ensure!(
            s["title"]["translation"]
                .as_str()
                .is_some_and(|t| t.is_empty() != translated),
            "Translation grammar mismatch for {i}: {s}"
        );
        grammar.push(s);
        if [1, 7, 8, 9].contains(&i) {
            shot(h, cx, out, &format!("desktop-title-{i}"), &mut records).await?;
        }
    }
    for i in (7..11).rev() {
        key(h, cx, "up")?;
        frame(h, cx).await?;
        identity(h, cx, i)?;
    }
    resize(h, cx, 390, 844).await?;
    shot(h, cx, out, "portrait-long-bilingual-shelf", &mut records).await?;
    click(h, cx, "rhine-open-album")?;
    shot(h, cx, out, "portrait-long-bilingual-album", &mut records).await?;
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    key(h, cx, "down")?;
    frame(h, cx).await?;
    identity(h, cx, 8)?;
    shot(h, cx, out, "portrait-graphemes", &mut records).await?;
    let graphemes = state(h, cx)?["title"]["glyphs"].clone();
    for expected in ["A\u{301}", "👩🏽‍🚀", "👨‍👩‍👧‍👦", "e\u{301}"] {
        anyhow::ensure!(
            graphemes
                .as_array()
                .unwrap()
                .iter()
                .any(|g| g["text"] == expected),
            "Split grapheme {expected}"
        );
    }
    resize(h, cx, 700, 390).await?;
    key(h, cx, "down")?;
    frame(h, cx).await?;
    identity(h, cx, 9)?;
    shot(h, cx, out, "short-long-title", &mut records).await?;
    resize(h, cx, 1100, 700).await?;
    key(h, cx, "up")?;
    frame(h, cx).await?;
    identity(h, cx, 8)?;
    shot(h, cx, out, "compact-graphemes", &mut records).await?;
    resize(h, cx, 1440, 960).await?;
    for i in (0..8).rev() {
        key(h, cx, "up")?;
        frame(h, cx).await?;
        identity(h, cx, i)?;
    }
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = false;
        cx.notify();
    })?;
    let start = std::time::Instant::now();
    let mut motion = Vec::new();
    for (key_name, wait) in [("down", 100), ("down", 80), ("up", 0)] {
        key(h, cx, key_name)?;
        motion.push(json!({"elapsedMs":start.elapsed().as_secs_f64()*1000.,"state":state(h,cx)?}));
        if wait > 0 {
            cx.background_executor()
                .timer(Duration::from_millis(wait))
                .await;
        }
    }
    frame(h, cx).await?;
    cx.background_executor()
        .timer(Duration::from_millis(500))
        .await;
    frame(h, cx).await?;
    identity(h, cx, 1)?;
    shot(h, cx, out, "desktop-interrupted-final", &mut records).await?;
    anyhow::ensure!(
        motion.iter().any(|s| s["state"]["title"]["moving"] == true),
        "No real title transition painted"
    );
    anyhow::ensure!(
        state(h, cx)?["title"]["moving"] == false,
        "Reel did not finish"
    );
    // A preference update while the next title is moving must complete its current destination.
    key(h, cx, "down")?;
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = true;
        cx.notify();
    })?;
    frame(h, cx).await?;
    identity(h, cx, 2)?;
    anyhow::ensure!(
        state(h, cx)?["title"]["moving"] == false,
        "Reduced motion did not settle"
    );
    // Metadata keeps its own artist/title identity even if another album has the same title.
    let original = state(h, cx)?["fullTitle"].as_str().unwrap().to_owned();
    h.update(cx, |v, _, cx| {
        let mut albums = v.albums.clone();
        albums[2].artist = "SAME TITLE UPDATED ARTIST".into();
        v.replace_catalog(albums, v.revision + 1, cx);
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state(h, cx)?["fullTitle"] == original,
        "Metadata update rewrote title"
    );
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.selected_album().unwrap().artist.clone())?
            == "SAME TITLE UPDATED ARTIST",
        "Metadata artist update missing"
    );
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Title probe played audio"
    );
    std::fs::write(
        out.join("title-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"records":records,"grammar":grammar,"motion":motion,"checks":{"keyboardNextPrevious":true,"titleIdentity":true,"graphemeIntegrity":true,"rollingPainted":true,"interruptedFinal":true,"reducedCompletes":true,"sameTitleMetadata":true,"noAudioPlayback":true}}),
        )?,
    )?;
    Ok(())
}
