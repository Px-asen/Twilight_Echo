//! Hidden Windows input path for empty-library demonstration and catalog replacement.
use super::*;
use serde_json::{Value, json};
type H = WindowHandle<RhineView>;
fn read(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx,|v,_,cx|json!({"demo":v.demonstration_active(),"selected":v.selected_album(),"cell":[v.scene.selected.lane,v.scene.selected.row],"albums":v.albums,"mode":format!("{:?}",v.mode),"workspace":format!("{:?}",v.workspace),"preferences":v.preferences,"status":v.status,"settings":cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("rhine-settings").and_then(|s|serde_json::from_str::<Value>(s).ok()),"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))
}
fn key(h: H, cx: &mut AsyncApp, k: &'static str) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse(k).unwrap(), cx)
    })?;
    Ok(())
}
async fn shot(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    name: &str,
    records: &mut Vec<Value>,
) -> Result<()> {
    frame(h, cx).await?;
    // Hidden windows create custom GPU surfaces on readback. Present the new
    // selected print before waiting for its authored 0.24 s reveal to settle.
    cx.update_window(h.into(), |_, w, _| {
        hidden(w)?;
        w.render_to_image()?;
        Ok::<_, anyhow::Error>(())
    })??;
    cx.background_executor()
        .timer(Duration::from_millis(300))
        .await;
    frame(h, cx).await?;
    snap(h, cx, out, name)?;
    let mut state = read(h, cx)?;
    state["name"] = json!(name);
    records.push(state);
    Ok(())
}
async fn reveal(h: H, cx: &mut AsyncApp, id: &str) -> Result<()> {
    for _ in 0..12 {
        let s = read(h, cx)?;
        let b = s["elements"][id][0]
            .as_array()
            .context(format!("missing {id}"))?;
        let p = s["elements"]["rhine-settings-page"][0]
            .as_array()
            .context("missing Settings page")?;
        let top = p[1].as_f64().unwrap();
        let bottom = top + p[3].as_f64().unwrap();
        let y = b[1].as_f64().unwrap();
        let height = b[3].as_f64().unwrap();
        if y >= top && y + height <= bottom {
            return Ok(());
        }
        let x = p[0].as_f64().unwrap() + p[2].as_f64().unwrap() * 0.75;
        let delta = if y < top {
            top - y + 20.
        } else {
            bottom - y - height - 20.
        };
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(x as f32), px((top + 20.) as f32)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(delta as f32))),
                    ..Default::default()
                }),
                cx,
            )
        })?;
        frame(h, cx).await?;
    }
    anyhow::bail!("unreachable {id}")
}
pub(super) async fn run(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    library: &twilight_pages::rhine::Page,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    let entity = h.update(cx, |_, _, cx| cx.entity())?;
    let subscription = cx.update(|cx| {
        cx.subscribe(&entity, |view, event: &RhineAction, cx| {
            let RhineAction::Host {
                method,
                params,
                request,
            } = event
            else {
                return;
            };
            let value = match method.as_str() {
                "music.metadata.read" => json!({"revision":1,"value":{"config":{}}}),
                "music.metadata.operate" => {
                    assert_eq!(
                        params["operation"], "status",
                        "demo attempted metadata action"
                    );
                    json!({})
                }
                "audio.read" => json!({"output":"controlled-host","devices":[]}),
                _ => json!({}),
            };
            let view = view.clone();
            let method = method.clone();
            let request = *request;
            cx.defer(move |cx| {
                view.update(cx, |v, cx| {
                    v.finish_host_request(&method, request, Ok(value), cx)
                })
            });
        })
    });
    let mut records = vec![];
    h.update(cx, |v, _, cx| {
        v.set_genres(vec![], cx);
        v.replace_catalog(vec![], 1, cx);
        v.set_playback(RhinePlayback::default(), cx);
    })?;
    frame(h, cx).await?;
    shot(h, cx, out, "empty-day", &mut records).await?;
    click(h, cx, "rhine-empty-library")?;
    shot(h, cx, out, "empty-settings", &mut records).await?;
    key(h, cx, "escape")?;
    shot(h, cx, out, "cancelled-empty", &mut records).await?;
    anyhow::ensure!(
        read(h, cx)?["demo"] == false,
        "cancel started demonstration"
    );
    let stored = h.update(cx, |v, _, _| v.preferences.selected_album.clone())?;
    click(h, cx, "rhine-empty-demo")?;
    shot(h, cx, out, "demo-day", &mut records).await?;
    anyhow::ensure!(
        read(h, cx)?["demo"] == true && read(h, cx)?["selected"]["id"] == "demo-sun",
        "demo did not select original sun card"
    );
    click(h, cx, "rhine-toggle-play")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-open-album")?;
    shot(h, cx, out, "demo-square-detail", &mut records).await?;
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        read(h, cx)?["mode"] == "Shelf",
        "Escape after opening detail did not return keyboard focus to shelf"
    );
    key(h, cx, "down")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-open-album")?;
    shot(h, cx, out, "demo-portrait-detail", &mut records).await?;
    anyhow::ensure!(
        read(h, cx)?["selected"]["id"] == "demo-night",
        "row input did not navigate demo"
    );
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    key(h, cx, "right")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-open-album")?;
    shot(h, cx, out, "demo-landscape-detail", &mut records).await?;
    anyhow::ensure!(
        read(h, cx)?["selected"]["id"] == "demo-mountain",
        "column input did not navigate demo"
    );
    click(h, cx, "rhine-empty-tracks-library")?;
    shot(h, cx, out, "demo-library", &mut records).await?;
    anyhow::ensure!(
        read(h, cx)?["settings"]["libraryAlbumCount"] == 0
            && read(h, cx)?["settings"]["canExportIntroductions"] == false,
        "demo populated real library controls"
    );
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.preferences.selected_album.clone())? == stored,
        "synthetic id persisted"
    );
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    let single_cell = read(h, cx)?["cell"].clone();
    for id in ["rhine-prev", "rhine-next"] {
        click(h, cx, id)?;
        frame(h, cx).await?;
        anyhow::ensure!(
            read(h, cx)?["cell"] == single_cell,
            "single-album arrow moved the repeated shelf"
        );
    }
    key(h, cx, "down")?;
    key(h, cx, "up")?;
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(800.), px(600.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-144.))),
                ..Default::default()
            }),
            cx,
        )
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        read(h, cx)?["cell"] == single_cell,
        "single-album key/wheel moved the repeated shelf"
    );
    click(h, cx, "rhine-tone-Night")?;
    let raw = h.update(cx, |_, w, _| {
        twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, 390, 844) })
        .await?;
    shot(h, cx, out, "demo-night-portrait", &mut records).await?;
    h.update(cx, |v, _, cx| {
        v.set_genres(library.genres.clone(), cx);
        v.replace_catalog(library.albums.clone(), 2, cx);
    })?;
    shot(h, cx, out, "real-night-portrait", &mut records).await?;
    anyhow::ensure!(
        read(h, cx)?["demo"] == false
            && !read(h, cx)?["selected"]["id"]
                .as_str()
                .unwrap()
                .starts_with("demo-"),
        "real catalog did not exit demo"
    );
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, 1440, 960) })
        .await?;
    frame(h, cx).await?;
    click(h, cx, "rhine-tone-Day")?;
    shot(h, cx, out, "real-day", &mut records).await?;
    h.update(cx, |v, _, cx| {
        v.set_genres(vec![], cx);
        v.replace_catalog(vec![], 3, cx);
    })?;
    shot(h, cx, out, "empty-again", &mut records).await?;
    anyhow::ensure!(read(h, cx)?["demo"] == false, "clear revived demonstration");
    click(h, cx, "rhine-library")?;
    frame(h, cx).await?;
    reveal(h, cx, "rhine-settings-demo").await?;
    click(h, cx, "rhine-settings-demo")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        read(h, cx)?["demo"] == true,
        "Settings demonstration entry failed"
    );
    h.update(cx, |v, _, cx| {
        v.set_genres(vec![], cx);
        v.replace_catalog(vec![], 4, cx);
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        read(h, cx)?["demo"] == true,
        "unchanged empty catalog removed demonstration"
    );
    click(h, cx, "rhine-settings")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-settings-tab-display")?;
    frame(h, cx).await?;
    reveal(h, cx, "rhine-settings-fold-developer").await?;
    click(h, cx, "rhine-settings-fold-developer")?;
    frame(h, cx).await?;
    reveal(h, cx, "rhine-settings-reload").await?;
    click(h, cx, "rhine-settings-reload")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        read(h, cx)?["demo"] == false,
        "reload persisted demonstration"
    );
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum")
                || e.starts_with("TogglePlayback")
                || e.contains("demo-")
                    && (e.starts_with("SavePreferences") || e.starts_with("RequestSelectedCover"))),
        "demo identity escaped to host actions"
    );
    std::fs::write(
        out.join("demo-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"noAudioPlayback":true,"records":records,"checks":{"settingsCancel":true,"threeOriginalCards":true,"keyboardNavigation":true,"singleAlbumNavigationDisabled":true,"preferencesPreserved":true,"realCatalogExitsDemo":true,"emptyRefreshPreservesDemo":true,"clearedRealCatalogStaysEmpty":true,"settingsEntry":true,"reloadClearsDemo":true,"noSyntheticPlayback":true},"events":events.lock().unwrap().clone()}),
        )?,
    )?;
    drop(subscription);
    Ok(())
}
