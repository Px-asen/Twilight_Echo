//! Dock and metadata pill have distinct clocks. Capture the actual painted Win32 scene,
//! using the same decoded picture as the original component's local video.
use super::*;
#[path = "playing_media_probe.rs"]
mod media_probe;
fn reveal(p: P, c: &mut AsyncApp, show: bool) -> anyhow::Result<()> {
    p.update(c, |v, _, cx| {
        v.page.update(cx, |page, cx| {
            page.model.mv_chrome_revealed = show;
            cx.notify()
        })
    })?;
    Ok(())
}
fn observe(p: P, c: &mut AsyncApp, path: Option<&Path>) -> anyhow::Result<Value> {
    let mut d = frame(p, c, path)?["dock"].clone();
    d["rects"]=c.update(|cx|{
        let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
        json!({"card":a.elements.get("pm-cinema-caption").and_then(|x|x.first()),"pill":a.elements.get("pm-cinema-pill").and_then(|x|x.first()),"exit":a.elements.get("pm-mv-exit").and_then(|x|x.first())})
    });
    Ok(d)
}
pub(super) async fn run_dock(
    p: P,
    c: &mut AsyncApp,
    out: &Path,
    actions: &Arc<Mutex<Vec<PlayingMusicAction>>>,
    file: std::path::PathBuf,
) -> anyhow::Result<()> {
    let image = image::open(file)?.to_rgba8();
    let (w, h) = image.dimensions();
    let video = Arc::new(twilight_gpu_fx::MvVideoSurface::new(Mode::Cinema));
    video.set_picture(Some(twilight_gpu_fx::MvDecodedPixels::Rgba(
        gpui::SurfaceRgbaFrame::from_rgba(w, h, image.into_raw().into()),
    )));
    p.update(c, |v, _, cx| {
        v.page.update(cx, |v, cx| {
            v.mv_surface = Some(video);
            v.set_bar_reserve(96., false);
            v.model.show_translation = true;
            v.model.movie.provider_id = "ncm".into();
            v.model.movie.quality_badge = "1080P".into();
            for l in &mut v.model.lines {
                l.translation = Some("译文 · 再听一遍".into());
            }
            cx.notify();
        })
    })?;
    let mut modes = serde_json::Map::new();
    for (tier, ms, pill_ms, bottom_ms) in [
        ("full", 260u64, 220., 240.),
        ("reduced", 120, 120., 120.),
        ("off", 0, 0., 0.),
    ] {
        project(p, c, false, true, "off")?;
        observe(p, c, None)?;
        project(p, c, true, true, tier)?;
        let first = observe(p, c, None)?;
        if ms > 0 {
            wait(c, ms / 5).await;
        }
        let entering = observe(p, c, Some(&out.join(format!("dock-{tier}-enter.png"))))?;
        if ms > 0 {
            anyhow::ensure!(
                first["opacity"] == 0.
                    && entering["opacity"]
                        .as_f64()
                        .is_some_and(|a| a > 0. && a < 1.)
                    && entering["clocks"][0][2].as_f64() == Some(ms as f64),
                "{tier} dock enter {first}/{entering}"
            );
        }
        wait(c, ms + 25).await;
        let shown = observe(p, c, Some(&out.join(format!("dock-{tier}-shown.png"))))?;
        anyhow::ensure!(
            shown["bottom"] == 116. && shown["pill_opacity"] == 1. && shown["opacity"] == 1.
        );
        reveal(p, c, false)?;
        observe(p, c, None)?;
        if ms > 0 {
            wait(c, 25).await;
        }
        let moving = observe(p, c, Some(&out.join(format!("dock-{tier}-hiding.png"))))?;
        anyhow::ensure!(
            moving["controls"] == false,
            "invisible control still interactive"
        );
        if ms > 0 {
            anyhow::ensure!(
                moving["clocks"][1][2].as_f64() == Some(bottom_ms)
                    && moving["clocks"][2][2].as_f64() == Some(pill_ms)
                    && moving["bottom"]
                        .as_f64()
                        .is_some_and(|v| v > 28. && v < 116.)
                    && moving["pill_opacity"]
                        .as_f64()
                        .is_some_and(|v| v > 0. && v < 1.),
                "{tier} dock chrome clocks {moving}"
            );
        }
        if tier == "reduced" {
            anyhow::ensure!(moving["pill_y"] == 0. && entering["y"] == 0.);
        }
        let hidden_point = center(c, "pm-mv-exit")?;
        pointer(p, c, hidden_point, "down", MouseButton::Left)?;
        pointer(p, c, hidden_point, "up", MouseButton::Left)?;
        anyhow::ensure!(actions.lock().unwrap().is_empty(), "hidden exit acted");
        wait(c, 260).await;
        let hidden = observe(p, c, Some(&out.join(format!("dock-{tier}-hidden.png"))))?;
        anyhow::ensure!(hidden["bottom"] == 28. && hidden["pill_opacity"] == 0.);
        reveal(p, c, true)?;
        observe(p, c, None)?;
        wait(c, 260).await;
        observe(p, c, None)?;
        project(p, c, false, true, tier)?;
        let leaving = observe(p, c, None)?;
        if ms > 0 {
            wait(c, ms / 5).await;
        }
        let leave_mid = observe(p, c, None)?;
        if ms > 0 {
            anyhow::ensure!(
                leaving["mount"] == true
                    && leave_mid["opacity"]
                        .as_f64()
                        .is_some_and(|a| a > 0. && a < 1.),
                "dock disappeared on release {leaving}/{leave_mid}"
            );
        }
        wait(c, ms + 25).await;
        anyhow::ensure!(observe(p, c, None)?["mount"] == false);
        modes.insert(tier.into(),json!({"enter":entering,"shown":shown,"chrome":moving,"hidden":hidden,"leave":leave_mid}));
    }
    project(p, c, true, true, "full")?;
    observe(p, c, None)?;
    wait(c, 310).await;
    observe(p, c, None)?;
    reveal(p, c, false)?;
    observe(p, c, None)?;
    wait(c, 35).await;
    let before = observe(p, c, None)?;
    reveal(p, c, true)?;
    let reverse = observe(p, c, None)?;
    let ms = reverse["clocks"][2][2].as_f64().unwrap_or(0.);
    anyhow::ensure!(
        ms > 0.
            && ms < 220.
            && reverse["clocks"][1][2]
                .as_f64()
                .is_some_and(|d| d > 0. && d < 240.),
        "chrome failed to reverse {reverse}"
    );
    wait(c, 280).await;
    project(p, c, false, true, "full")?;
    observe(p, c, None)?;
    wait(c, 40).await;
    project(p, c, true, true, "full")?;
    let remount = observe(p, c, None)?;
    anyhow::ensure!(
        remount["opacity"] == 0. && remount["clocks"][0][2] == 260.,
        "Vue remount did not enter fresh {remount}"
    );
    wait(c, 310).await;
    observe(p, c, None)?;
    let exit = center(c, "pm-mv-exit")?;
    pointer(p, c, exit, "move", MouseButton::Left)?;
    wait(c, 180).await;
    pointer(p, c, exit, "down", MouseButton::Left)?;
    pointer(p, c, point(px(12.), px(22.)), "drag", MouseButton::Left)?;
    pointer(p, c, point(px(12.), px(22.)), "up", MouseButton::Left)?;
    anyhow::ensure!(
        actions.lock().unwrap().is_empty(),
        "exit fired on a canceled click"
    );
    key(p, c, "enter")?;
    anyhow::ensure!(
        std::mem::take(&mut *actions.lock().unwrap())
            == [PlayingMusicAction::SetMvMode(Mode::Ambient)],
        "keyboard exit missing"
    );
    crate::app_controller::navigation_motion_probe::resize(p, 800., 720., c).await?;
    project(p, c, true, true, "off")?;
    reveal(p, c, false)?;
    let narrow = observe(p, c, Some(&out.join("dock-narrow-hidden.png")))?;
    let bounds = &narrow["rects"];
    let card_bottom = bounds["card"][1].as_f64().unwrap() + bounds["card"][3].as_f64().unwrap();
    let ph = bounds["pill"][3].as_f64().unwrap();
    anyhow::ensure!(
        (card_bottom - (720. - 28. - 10. - ph)).abs() < 2.,
        "hidden pill lost narrow layout slot {narrow}"
    );
    let normal = p.update(c, |v, _, cx| v.page.read(cx).model.clone())?;
    p.update(c, |v, _, cx| {
        v.page.update(cx, |v, cx| {
            let mut long = v.model.clone();
            for line in &mut long.lines {
                line.text = "歌词长行 · ".repeat(28);
                line.translation = Some("译文第二行 · ".repeat(12));
            }
            v.update_model(long, false);
            cx.notify();
        })
    })?;
    let long = observe(p, c, Some(&out.join("dock-narrow-long.png")))?;
    let lh = long["rects"]["card"][3].as_f64().unwrap();
    anyhow::ensure!(
        lh > 100. && lh < 250.,
        "cinema caption clipped or exploded when wrapping {long}"
    );
    fs::write(
        out.join("dock-result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"modes":modes,"reverse":[before,reverse],"remount":remount,"hiddenInert":true,"keyboardExit":true,"narrow":narrow,"long":long}),
        )?,
    )?;
    crate::app_controller::navigation_motion_probe::resize(p, 1264., 727., c).await?;
    // Timing of an ordinary song is not measured with the narrow-layout stress
    // fixture's sixteen paragraph-length captions still mounted.
    p.update(c, |v, _, cx| {
        v.page.update(cx, |v, cx| {
            v.update_model(normal, false);
            cx.notify();
        })
    })?;
    frame(p, c, None)?;
    Box::pin(media_probe::run(p, c, out)).await?;
    Ok(())
}
