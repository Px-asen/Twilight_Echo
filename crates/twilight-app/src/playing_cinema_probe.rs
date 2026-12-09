//! Measures the rendered stage after actual menu and dock inputs, without a network stream.
use super::*;
#[path="playing_dock_probe.rs"] mod dock_probe;
use twilight_gpu_fx::MvDisplayMode as Mode;

fn project(p: P, c: &mut AsyncApp, hidden: bool, ready: bool, tier: &str) -> anyhow::Result<()> {
    p.update(c, |v, _, cx| {
        v.page.update(cx, |v, cx| {
            v.model.movie.active_track = true;
            v.model.movie.available = true;
            v.model.movie.enabled = true;
            v.model.mv_enabled = ready;
            v.model.mv_mode = if hidden { Mode::Cinema } else { Mode::Ambient };
            v.model.mv_chrome_revealed = true;
            v.stage.full_motion = tier == "full";
            v.stage.motion_off = tier == "off";
            cx.notify();
        })
    })?;
    Ok(())
}
fn frame(p: P, c: &mut AsyncApp, shot: Option<&Path>) -> anyhow::Result<Value> {
    c.update_window(p.into(), |_, w, cx| {
        safe_window(w)?;
        w.refresh();
        w.draw(cx).clear(cx);
        let text = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .values
            .get("pm-cinema-stage")
            .ok_or_else(|| anyhow::anyhow!("stage not rendered"))?
            .clone();
        if let Some(dest) = shot {
            w.render_to_image()?.save(dest)?;
        }
        Ok::<_, anyhow::Error>(serde_json::from_str::<Value>(&text)?)
    })?
}
async fn wait(c: &mut AsyncApp, ms: u64) {
    c.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
}
pub(super) async fn run(
    p: P,
    c: &mut AsyncApp,
    out: &Path,
    actions: &Arc<Mutex<Vec<PlayingMusicAction>>>,
) -> anyhow::Result<()> {
    project(p, c, false, false, "full")?;
    draw(p, c)?;
    let at = point(px(540.), px(120.));
    pointer(p, c, at, "down", MouseButton::Right)?;
    pointer(p, c, at, "up", MouseButton::Right)?;
    let target = center(c, "pm-mv-cinema")?;
    pointer(p, c, target, "down", MouseButton::Left)?;
    pointer(p, c, target, "up", MouseButton::Left)?;
    anyhow::ensure!(
        std::mem::take(&mut *actions.lock().unwrap())
            == [PlayingMusicAction::SetMvMode(Mode::Cinema)],
        "cinema menu did not request the mode exactly once"
    );
    // Choosing cinema before a first video PTS must not hide the player.
    project(p, c, true, false, "full")?;
    let waiting = frame(p, c, Some(&out.join("awaiting-video.png")))?;
    anyhow::ensure!(waiting["alpha"] == 1. && waiting["hidden"] == false);
    let mut profiles = serde_json::Map::new();
    for (tier, duration) in [("full", 320u64), ("reduced", 100), ("off", 0)] {
        project(p, c, false, false, tier)?;
        frame(p, c, None)?;
        project(p, c, true, true, tier)?;
        let first = frame(p, c, None)?;
        let mid = if duration > 0 {
            wait(c, duration / 4).await;
            frame(p, c, Some(&out.join(format!("{tier}-fade.png"))))?
        } else {
            first.clone()
        };
        let alpha = mid["alpha"].as_f64().unwrap();
        let y = mid["y"].as_f64().unwrap();
        if duration > 0 {
            anyhow::ensure!(
                first["moving"] == true
                    && mid["clock"][2].as_f64() == Some(duration as f64)
                    && alpha > 0.
                    && alpha < 1.,
                "{tier} missing fade {mid}"
            );
            anyhow::ensure!(
                if tier == "full" {
                    (y - 12. * (1. - alpha)).abs() < 0.002
                } else {
                    y == 0.
                },
                "{tier} translated incorrectly {mid}"
            );
            wait(c, duration).await;
        }
        let hidden = frame(p, c, Some(&out.join(format!("{tier}-hidden.png"))))?;
        anyhow::ensure!(hidden["alpha"] == 0. && hidden["moving"] == false);
        if tier == "full" {
            let exit = center(c, "pm-mv-exit")?;
            pointer(p, c, exit, "down", MouseButton::Left)?;
            pointer(p, c, exit, "up", MouseButton::Left)?;
            anyhow::ensure!(
                std::mem::take(&mut *actions.lock().unwrap())
                    == [PlayingMusicAction::SetMvMode(Mode::Ambient)],
                "return to lyrics was not clickable"
            );
        }
        project(p, c, false, true, tier)?;
        let returning = frame(p, c, None)?;
        if duration > 0 {
            anyhow::ensure!(returning["moving"] == true);
            wait(c, duration + 20).await;
        }
        let final_pose = frame(p, c, None)?;
        anyhow::ensure!(final_pose["alpha"] == 1. && final_pose["y"] == 0.);
        profiles.insert(
            tier.into(),
            json!({"first":first,"mid":mid,"hidden":hidden,"return":returning,"final":final_pose}),
        );
    }
    project(p, c, true, true, "full")?;
    frame(p, c, None)?;
    wait(c, 35).await;
    let before = frame(p, c, None)?;
    project(p, c, false, true, "full")?;
    let after = frame(p, c, None)?;
    let ms = after["clock"][2]
        .as_f64()
        .ok_or_else(|| anyhow::anyhow!("no mid-flight reverse {before}/{after}"))?;
    anyhow::ensure!(
        ms > 0. && ms < 320. && (ms / 320. - after["clock"][1].as_f64().unwrap()).abs() < 0.001
    );
    wait(c, 350).await;
    anyhow::ensure!(frame(p, c, None)?["alpha"] == 1.);
    fs::write(
        out.join("cinema-result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"menuRequestedCinema":true,"dockReturnedToLyrics":true,"waitingForVideo":waiting,"profiles":profiles,"reverse":[before,after]}),
        )?,
    )?;
    if let Some(file)=std::env::var_os("TWILIGHT_GPUI_MV_DOCK_FRAME"){dock_probe::run_dock(p,c,out,actions,file.into()).await?;}
    Ok(())
}
