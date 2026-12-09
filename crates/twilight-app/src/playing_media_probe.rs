//! Exercise the same uploaded frame as the reference while the live player compositor changes mode.
use super::*;
pub(super) async fn run(p: P, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    p.update(c, |v, _, cx| {
        v.page.update(cx, |page, cx| {
            page.stage.page_background_ink = Some((gpui::Hsla::white(), gpui::Hsla::white()));

            page.stage.mv_dark_text = true;
            cx.notify()
        })
    })?;
    let mut profiles = serde_json::Map::new();
    for (tier, group_ms, picture_ms) in [
        ("full", 480., 420.),
        ("reduced", 120., 120.),
        ("off", 0., 0.),
    ] {
        project(p, c, false, false, "off")?;
        let clear = frame(p, c, Some(&out.join(format!("video-{tier}-clear.png"))))?;
        anyhow::ensure!(clear["media"]["group"] == 0.);
        project(p, c, false, true, tier)?;
        frame(p, c, None)?;
        if group_ms > 0. {
            wait(c, 30).await;
        }
        let loading = frame(p, c, Some(&out.join(format!("video-{tier}-load.png"))))?;
        if group_ms > 0. {
            anyhow::ensure!(
                loading["media"]["clocks"][0][2] == group_ms
                    && loading["media"]["group"]
                        .as_f64()
                        .is_some_and(|v| v > 0. && v < 1.),
                "group did not enter {tier} {loading}"
            );
        }
        wait(c, group_ms as u64 + 20).await;
        let ambient = frame(p, c, Some(&out.join(format!("video-{tier}-ambient.png"))))?;
        anyhow::ensure!(
            ambient["media"]["group"] == 1.
                && (ambient["media"]["picture"].as_f64().unwrap() - 0.24).abs() < 1e-4
        );
        project(p, c, true, true, tier)?;
        frame(p, c, None)?;
        if picture_ms > 0. {
            wait(c, 30).await;
        }
        let entering = frame(p, c, Some(&out.join(format!("video-{tier}-switch.png"))))?;
        if picture_ms > 0. {
            anyhow::ensure!(
                entering["media"]["clocks"][1][2] == picture_ms
                    && entering["media"]["picture"]
                        .as_f64()
                        .is_some_and(|v| v > 0.24 && v < 1.),
                "video did not switch {tier} {entering}"
            );
        }
        wait(c, picture_ms as u64 + 30).await;
        let cinema = frame(p, c, Some(&out.join(format!("video-{tier}-cinema.png"))))?;
        anyhow::ensure!(cinema["media"]["picture"] == 1.);
        project(p, c, false, true, tier)?;
        frame(p, c, None)?;
        if picture_ms > 0. {
            wait(c, 30).await;
        }
        let returning = frame(p, c, Some(&out.join(format!("video-{tier}-return.png"))))?;
        if picture_ms > 0. {
            anyhow::ensure!(
                returning["media"]["clocks"][2][2] == picture_ms
                    && returning["media"]["tint"]
                        .as_f64()
                        .is_some_and(|v| v > 0. && v < 1.),
                "scrim did not change {tier} {returning}"
            );
        }
        wait(c, picture_ms as u64 + 30).await;
        project(p, c, false, false, tier)?;
        frame(p, c, None)?;
        if group_ms > 0. {
            wait(c, 30).await;
        }
        let unload = frame(p, c, Some(&out.join(format!("video-{tier}-unload.png"))))?;
        if group_ms > 0. {
            anyhow::ensure!(
                unload["media"]["clocks"][0][2] == group_ms
                    && unload["media"]["group"]
                        .as_f64()
                        .is_some_and(|v| v > 0. && v < 1.),
                "backdrop lost its exit {tier} {unload}"
            );
        }
        wait(c, group_ms as u64 + 20).await;
        let final_pose = frame(p, c, None)?;
        anyhow::ensure!(final_pose["media"]["mount"] == false);
        profiles.insert(tier.into(),json!({"load":loading["media"],"ambient":ambient["media"],"switch":entering["media"],"cinema":cinema["media"],"return":returning["media"],"unload":unload["media"]}));
    }
    p.update(c, |v, _, cx| {
        v.page.update(cx, |v, cx| {
            v.stage.mv_dark_text = false;
            v.model.theme_mode = twilight_ui::ThemeMode::Light;
            cx.notify();
        })
    })?;
    project(p, c, false, true, "off")?;
    let theme_owned = frame(p, c, Some(&out.join("video-theme-owned.png")))?;
    anyhow::ensure!(
        theme_owned["media"]["tint"] == 0.,
        "pure white application theme alone must not lighten the scrim"
    );
    fs::write(
        out.join("media-result.json"),
        serde_json::to_vec_pretty(&json!({"passed":true,"profiles":profiles}))?,
    )?;
    Ok(())
}
