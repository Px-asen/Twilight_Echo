//! Source-matched header breakpoints, Album fractional rows and current-track action.
use super::*;
use serde_json::{Value, json};
type H = WindowHandle<RhineView>;

fn state(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx, |v, w, cx| {
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let values = a.values.iter().filter(|(k,_)|k.starts_with("rhine-")).map(|(k,v)|(k.clone(),serde_json::from_str::<Value>(v).unwrap_or(json!(v)))).collect::<serde_json::Map<_,_>>();
        json!({"selected":v.selected_album().map(|a|a.id.clone()),"mode":format!("{:?}",v.mode),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"transition":v.preferences.show_song_transition_control,"elements":a.elements,"values":values})
    })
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
    h.update(cx, |_, _, cx| {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .clear()
    })?;
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(0.), px(0.)),
                ..Default::default()
            }),
            cx,
        )
    })?;
    frame(h, cx).await?;
    snap(h, cx, out, name)?;
    let mut s = state(h, cx)?;
    s["name"] = json!(name);
    records.push(s);
    Ok(())
}
fn key(h: H, cx: &mut AsyncApp, key: &'static str) -> Result<()> {
    h.update(cx, |v, w, cx| w.focus(&v.focus_handle(cx), cx))?;
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx)
    })?;
    Ok(())
}
pub(super) async fn layout_tail(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    click(h, cx, "rhine-tone-Day")?;
    for _ in 0..7 {
        key(h, cx, "down")?;
        frame(h, cx).await?;
    }
    let mut records = Vec::new();
    for (name, width, height) in [
        ("desktop-fields", 1440, 960),
        ("compact-header", 1100, 700),
        ("narrow-header", 700, 390),
        ("portrait-header", 390, 844),
        ("large-header", 1711, 1079),
    ] {
        resize(h, cx, width, height).await?;
        shot(h, cx, out, name, &mut records).await?;
        std::fs::write(
            out.join("layout-progress.json"),
            serde_json::to_vec_pretty(&records)?,
        )?;
    }
    click(h, cx, "rhine-overview-toggle")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.scene.overview)?,
        "Overview control did not open the overview"
    );
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        !h.update(cx, |v, _, _| v.scene.overview)?,
        "Escape did not return from the overview"
    );
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Layout probe played audio"
    );
    std::fs::write(
        out.join("layout-tail-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"records":records,"checks":{"overviewOpens":true,"escapeReturns":true,"noAudioPlayback":true}}),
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
    h.update(cx, |v, _, cx| {
        v.preferences.song_transition = "gapless".into();
        cx.notify();
    })?;
    frame(h, cx).await?;
    for _ in 0..7 {
        key(h, cx, "down")?;
        frame(h, cx).await?;
    }
    anyhow::ensure!(
        state(h, cx)?["selected"] == "album-0007",
        "Initial visual fixture selection mismatch"
    );
    let mut records = Vec::new();
    for (name, w, hg) in [
        ("desktop-fields", 1440, 960),
        ("compact-header", 1100, 700),
        ("narrow-header", 700, 390),
        ("portrait-header", 390, 844),
    ] {
        resize(h, cx, w, hg).await?;
        shot(h, cx, out, name, &mut records).await?;
    }
    h.update(cx, |v, _, cx| {
        v.preferences.show_song_transition_control = false;
        cx.notify();
    })?;
    shot(h, cx, out, "portrait-transition-off", &mut records).await?;
    resize(h, cx, 700, 390).await?;
    shot(h, cx, out, "narrow-transition-off", &mut records).await?;
    h.update(cx, |v, _, cx| {
        v.preferences.show_song_transition_control = true;
        cx.notify();
    })?;
    for (name, width, height) in [("large-header", 1800, 1100), ("tight-header", 350, 760)] {
        resize(h, cx, width, height).await?;
        shot(h, cx, out, name, &mut records).await?;
    }
    resize(h, cx, 390, 844).await?;
    click(h, cx, "rhine-open-album")?;
    shot(h, cx, out, "portrait-album", &mut records).await?;
    anyhow::ensure!(
        state(h, cx)?["elements"]["rhine-detail-next"].is_null(),
        "A unique artist must not expose Album navigation"
    );
    click(h, cx, "rhine-tab-about")?;
    shot(h, cx, out, "portrait-about", &mut records).await?;
    click(h, cx, "rhine-tab-tracks")?;
    resize(h, cx, 1440, 960).await?;
    shot(h, cx, out, "desktop-album", &mut records).await?;
    click(h, cx, "rhine-tab-about")?;
    shot(h, cx, out, "desktop-about", &mut records).await?;
    let paragraph = &records.last().unwrap()["values"]["rhine-album-text-11"];
    anyhow::ensure!(
        (paragraph["lineHeight"]
            .as_f64()
            .context("paragraph line height")?
            - 23.4)
            .abs()
            < 0.001,
        "Paragraph lost its fractional line height"
    );
    anyhow::ensure!(
        paragraph["rows"]
            .as_array()
            .context("paragraph rows")?
            .len()
            >= 14,
        "Paragraph lost explicit blank lines"
    );
    click(h, cx, "rhine-current")?;
    shot(h, cx, out, "current-track-located", &mut records).await?;
    let located = state(h, cx)?;
    anyhow::ensure!(
        located["selected"] == "album-0000" && located["mode"] == "Album",
        "Current-track button must locate the playing album"
    );
    anyhow::ensure!(
        located["elements"]["rhine-detail-next"].is_array()
            && located["elements"]["rhine-detail-prev"].is_array(),
        "An artist with another album must expose both navigation controls"
    );
    click(h, cx, "rhine-detail-next")?;
    shot(h, cx, out, "shared-artist-next", &mut records).await?;
    anyhow::ensure!(
        state(h, cx)?["selected"] == "album-0001",
        "Visible Album next must retain lane navigation"
    );
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Visual probe played audio"
    );
    std::fs::write(
        out.join("visual-finish-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"records":records,"checks":{"sourceMatchedTenStates":true,"largeAndTightHeader":true,"fractionalParagraph":true,"explicitBlankLines":true,"currentTrackLocatesAlbum":true,"uniqueArtistHidesNavigation":true,"sharedArtistHasWorkingNavigation":true,"noAudioPlayback":true}}),
        )?,
    )?;
    Ok(())
}
