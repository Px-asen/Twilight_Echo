use super::*;
pub(super) fn visibility(stage: &str) -> Option<&'static str> {
    match stage {
        "hero-hidden" | "hero-inactive" => Some("hidden"),
        "hero-auto" | "hero-auto-standard" => Some("autoHide"),
        "hero-visible" => Some("visible"),
        _ => None,
    }
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    stage: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let press = super::super::lyrics_settings_probe::click;
    let mut checks = Vec::new();
    let play = rt.app().playback();
    let native = play.native().expect("Bridge engine");
    let output = native.engine.playback_info()?.output_info.actual_backend;
    anyhow::ensure!(output == "bridge-pcm");
    let shot = snapshot(h, out, stage, cx)?;
    let transport = matches!(stage, "hero-auto" | "hero-hidden");
    anyhow::ensure!(
        shot["count"] == 12 && shot["controls"].get("home-hero-next").is_some() == transport,
        "wrong handoff: {}",
        shot["current"]
    );
    if transport {
        for (action, expected) in [("home-hero-next", "a2"), ("home-hero-prev", "a1")] {
            press(h, action, cx)?;
            frame(h, cx).await?;
            let state = play.snapshot();
            let queue = state.window.as_ref().unwrap();
            anyhow::ensure!(
                state.clock.track_id == expected && queue.queue.total == 12,
                "step {action}: {:?}",
                state.clock
            );
            checks.push(json!({"control":action,"id":state.clock.track_id,"index":queue.queue.index,"total":queue.queue.total,"queue":queue.queue.id}));
        }
        if play.snapshot().clock.state == twilight_core::playback::PlaybackTransportState::Playing {
            press(h, "home-hero-play", cx)?;
            frame(h, cx).await?;
        }
        let frac = 0.317;
        h.update(cx, |_, w, cx| {
            let rect =
                cx.global::<twilight_ui::audit::NativeUiAudit>().elements["home-hero-seek"][0];
            let p = gpui::point(px(rect[0] + rect[2] * frac), px(rect[1] + rect[3] / 2.));
            w.dispatch_event(
                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                    button: gpui::MouseButton::Left,
                    position: p,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                    button: gpui::MouseButton::Left,
                    position: p,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        })?;
        frame(h, cx).await?;
        let state = play.snapshot();
        anyhow::ensure!(
            state.clock.duration > 0.
                && (state.clock.position / state.clock.duration - f64::from(frac)).abs() < 0.005,
            "seek {:?}",
            state.clock
        );
        let pic = snapshot(h, out, &format!("{stage}-seek"), cx)?;
        let projected = h.update(cx, |v, _, cx| v.local_pages.read(cx).model.playback.clone())?;
        anyhow::ensure!(
            (projected.position_sec - state.clock.position).abs() < 1.,
            "UI didn't follow seek {} vs {}",
            projected.position_sec,
            state.clock.position
        );
        checks.push(json!({"clickFraction":frac,"clock":state.clock,"projectedSeconds":projected.position_sec,"current":pic["current"],"bridge":output}));
    }
    fs::write(
        out.join(format!("{stage}-checks.json")),
        serde_json::to_vec_pretty(&checks)?,
    )?;
    Ok(())
}
