use super::*;
pub(super) async fn frames(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut rows = Vec::new();
    loop {
        let (state, image) = cx.update_window(h.into(), |_, w, cx| {
            anyhow::ensure!(
                w.is_visible()
                    && unsafe { GetForegroundWindow() }
                        != crate::capture::extract_window_hwnd(w).unwrap()
            );
            w.refresh();
            w.draw(cx).clear(cx);
            let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let mut state: Value = serde_json::from_str(
                audit
                    .values
                    .get("main-route-motion")
                    .ok_or_else(|| anyhow::anyhow!("route surface not painted"))?,
            )?;
            state["ms"] = (start.elapsed().as_secs_f64() * 1000.).into();
            state["scale"] = w.scale_factor().into();
            Ok::<_, anyhow::Error>((state, w.render_to_image()?))
        })??;
        rows.push((state, image));
        if start.elapsed() > Duration::from_millis(550) {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(10))
            .await;
    }
    let mut states = vec![];
    for (i, (mut s, image)) in rows.into_iter().enumerate() {
        let file = format!("{name}-{i:02}.png");
        image.save(out.join(&file))?;
        s["file"] = file.into();
        states.push(s);
    }
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&states)?,
    )?;
    Ok(states)
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    frames(h, out, "initial", cx).await?;
    for (pref, button, page, name, direction) in [
        (
            twilight_core::MotionPreference::Full,
            "nav-item-search",
            "search",
            "down",
            "Some(Down)",
        ),
        (
            twilight_core::MotionPreference::Full,
            "nav-item-local-home",
            "local-home",
            "up",
            "Some(Up)",
        ),
        (
            twilight_core::MotionPreference::Reduced,
            "nav-item-search",
            "search",
            "reduced",
            "Some(Down)",
        ),
        (
            twilight_core::MotionPreference::Off,
            "nav-item-local-home",
            "local-home",
            "off",
            "Some(Up)",
        ),
    ] {
        rt.app()
            .update_settings(|settings| settings.motion_preference = pref)?;
        h.update(cx, |v, _, cx| v.sync_shell_chrome(cx))?;
        click(h, button, cx)?;
        let states = frames(h, out, name, cx).await?;
        let last = states.last().unwrap();
        anyhow::ensure!(
            last["page"] == page && last["moving"] == false && last["in"] == json!([0., 0., 1.]),
            "{name}: {last}"
        );
        if name == "off" {
            anyhow::ensure!(states.iter().all(|s| s["moving"] != true));
            continue;
        }
        let moving: Vec<_> = states
            .iter()
            .filter(|s| s["page"] == page && s["moving"] == true)
            .collect();
        anyhow::ensure!(
            moving
                .iter()
                .any(|s| s["in"][2].as_f64().is_some_and(|a| a > 0.01 && a < 0.99)),
            "{name} missed intermediate"
        );
        anyhow::ensure!(
            moving.iter().any(|s| s["out"].is_array()) && last["direction"] == direction,
            "{name} lost old surface or direction"
        );
        if name == "reduced" {
            anyhow::ensure!(moving.iter().all(|s| s["in"][0] == 0. && s["in"][1] == 0.));
        } else {
            let sign = if name == "down" { 1. } else { -1. };
            anyhow::ensure!(
                moving
                    .iter()
                    .any(|s| s["in"][1].as_f64().unwrap() * sign > 1.)
            );
        }
    }
    rt.app().update_settings(|s| s.motion_preference = twilight_core::MotionPreference::Full)?;
    h.update(cx, |v, _, cx| v.sync_shell_chrome(cx))?;
    click(h, "od-radio", cx)?;
    let link = frames(h, out, "internal-link", cx).await?;
    anyhow::ensure!(link.last().unwrap()["page"] == "radio", "dashboard shortcut did not open radio");
    click(h, "tb-back", cx)?;
    for (name, page, direction, sign) in [("back", "local-home", "Some(Back)", -1.), ("forward", "radio", "Some(Forward)", 1.)] {
        if name == "forward" {
            cx.update_window(h.into(), |_, w, cx| {
                w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                    button: gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward),
                    position: gpui::point(px(520.), px(450.)),
                    click_count: 1, ..Default::default()
                }), cx);
            })?;
        }
        let states = frames(h, out, name, cx).await?;
        let end = states.last().unwrap();
        anyhow::ensure!(end["page"] == page && end["direction"] == direction && end["moving"] == false, "{name}: {end}");
        anyhow::ensure!(states.iter().any(|s| s["in"][0].as_f64().unwrap_or(0.) * sign > 1.
            && s["in"][2].as_f64().is_some_and(|a| a > 0.01 && a < 0.99)
            && s["out"][0].as_f64().unwrap_or(0.) * sign < -0.1), "{name}: no opposing horizontal travel");
    }
    Ok(())
}
