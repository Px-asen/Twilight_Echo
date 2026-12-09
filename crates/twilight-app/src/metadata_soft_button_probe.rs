use super::*;
use gpui::{KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
fn input(
    h: H,
    point: gpui::Point<gpui::Pixels>,
    kind: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let event = match kind {
            "move" => PlatformInput::MouseMove(MouseMoveEvent {
                position: point,
                ..Default::default()
            }),
            "down" => PlatformInput::MouseDown(MouseDownEvent {
                position: point,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            "up" => PlatformInput::MouseUp(MouseUpEvent {
                position: point,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            _ => unreachable!(),
        };
        w.dispatch_event(event, cx);
    })?;
    Ok(())
}
fn midpoint(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<gpui::Point<gpui::Pixels>> {
    cx.update_window(h.into(), |_, w, cx| {
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(&format!("{id}-box"))
            .and_then(|b| b.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("button not drawn: {id}"))?;
        let p = gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        anyhow::ensure!(p.x > px(0.) && p.x < w.viewport_size().width);
        Ok(p)
    })?
}
async fn reveal(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<gpui::Point<gpui::Pixels>> {
    for _ in 0..3 {
        super::layout::settle(h, cx).await?;
        let p = midpoint(h, id, cx)?;
        if (110. ..=620.).contains(&p.y.as_f32()) {
            return Ok(p);
        }
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(740.), px(370.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(360.) - p.y)),
                    ..Default::default()
                }),
                cx,
            );
        })?;
    }
    midpoint(h, id, cx)
}
async fn shoot(
    h: H,
    id: &str,
    name: &str,
    out: &Path,
    results: &mut serde_json::Map<String, Value>,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    let (mut state, img) = cx.update_window(h.into(), |_, w, cx| {
        anyhow::ensure!(
            w.is_visible()
                && unsafe { GetForegroundWindow() }
                    != crate::capture::extract_window_hwnd(w).unwrap()
        );
        w.refresh();
        w.draw(cx).clear(cx);
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let mut info: Value = serde_json::from_str(
            a.values
                .get(&format!("{id}-state"))
                .ok_or_else(|| anyhow::anyhow!("no state {id}"))?,
        )?;
        info["box"] = json!(a.elements[&format!("{id}-box")][0]);
        info["scaleFactor"] = w.scale_factor().into();
        Ok::<_, anyhow::Error>((info, w.render_to_image()?))
    })??;
    let file = format!("soft-{name}.png");
    img.save(out.join(&file))?;
    state["file"] = file.into();
    results.insert(name.into(), state.clone());
    fs::write(
        out.join("soft-result.json"),
        serde_json::to_vec_pretty(&results)?,
    )?;
    Ok(state)
}
pub(super) async fn run(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    const ENABLE: &str = "metadata-enable-all";
    const CHECK: &str = "metadata-check-availability";
    h.update(cx, |v, w, cx| {
        v.set_active_tool(Some(TitleBarTool::Settings), cx);
        v.shared.lock().unwrap().settings_workspace.active_section = SettingsSectionKey::Library;
        v.refresh_settings_projection();
        w.refresh();
        cx.notify()
    })?;
    delay(420, cx).await;
    super::layout::settle(h, cx).await?;
    click(h, "music-metadata-toggle", cx)?;
    until(
        h,
        "metadata ready",
        |v, _| {
            let s = v.shared.lock().unwrap();
            s.settings_workspace.music_metadata.open
                && !s.settings_workspace.music_metadata.policy_loading
        },
        cx,
    )
    .await?;
    let outside = gpui::point(px(12.), px(130.));
    let mut results = serde_json::Map::new();
    let button = reveal(h, ENABLE, cx).await?;
    input(h, outside, "move", cx)?;
    delay(200, cx).await;
    shoot(h, ENABLE, "normal", out, &mut results, cx).await?;
    input(h, button, "move", cx)?;
    delay(22, cx).await;
    shoot(h, ENABLE, "hover-mid", out, &mut results, cx).await?;
    delay(210, cx).await;
    let hover = shoot(h, ENABLE, "hover", out, &mut results, cx).await?;
    anyhow::ensure!(
        hover["mix"].as_f64().unwrap_or(0.) > 0.99,
        "hover state not reached"
    );
    input(h, button, "down", cx)?;
    delay(90, cx).await;
    shoot(h, ENABLE, "pressed", out, &mut results, cx).await?;
    input(h, outside, "move", cx)?;
    input(h, outside, "up", cx)?;
    let availability = reveal(h, CHECK, cx).await?;
    let gate = super::super::super::settings_controller::hold_metadata_policy_for_probe();
    for k in ["move", "down", "up"] {
        input(h, availability, k, cx)?;
    }
    until(
        h,
        "actual metadata query pending",
        |v, _| {
            v.shared
                .lock()
                .unwrap()
                .settings_workspace
                .music_metadata
                .policy_loading
        },
        cx,
    )
    .await?;
    delay(180, cx).await;
    let disabled = shoot(h, CHECK, "disabled-hover", out, &mut results, cx).await?;
    anyhow::ensure!(disabled["disabled"] == true);
    input(h, outside, "move", cx)?;
    delay(180, cx).await;
    shoot(h, CHECK, "disabled", out, &mut results, cx).await?;
    let p = reveal(h, ENABLE, cx).await?;
    for k in ["move", "down", "up"] {
        input(h, p, k, cx)?;
    }
    anyhow::ensure!(
        !h.update(cx, |v, _, _| v
            .shared
            .lock()
            .unwrap()
            .settings_workspace
            .music_metadata
            .new_imports)?,
        "disabled button invoked its command"
    );
    let _ = gate.send(());
    until(
        h,
        "metadata query restored",
        |v, _| {
            !v.shared
                .lock()
                .unwrap()
                .settings_workspace
                .music_metadata
                .policy_loading
        },
        cx,
    )
    .await?;
    input(h, outside, "move", cx)?;
    let _ = reveal(h, CHECK, cx).await?;
    shoot(h, CHECK, "available", out, &mut results, cx).await?;
    let p = reveal(h, ENABLE, cx).await?;
    input(h, p, "move", cx)?;
    input(h, p, "down", cx)?;
    input(h, outside, "move", cx)?;
    input(h, outside, "up", cx)?;
    super::layout::settle(h, cx).await?;
    let input_focus = cx.update_window(h.into(), |_, w, cx| {
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let state: Value = serde_json::from_str(&a.values["metadata-enable-all-state"])?;
        anyhow::ensure!(
            state["hasFocus"] == true && state["focusVisible"] == false,
            "pointer input didn't focus the enabled control: {state}"
        );
        w.focused(cx)
            .ok_or_else(|| anyhow::anyhow!("window has no input focus"))
    })??;
    for (key, returns) in [("tab", false), ("shift-tab", true)] {
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: gpui::Keystroke::parse(key).unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            );
        })?;
        super::layout::settle(h, cx).await?;
        let visited = cx.update_window(h.into(), |_, w, cx| w.focused(cx))?;
        anyhow::ensure!(
            visited.is_some() && (visited.as_ref() == Some(&input_focus)) == returns,
            "{key}: focus before {input_focus:?}, after {visited:?}"
        );
    }
    let focus = shoot(h, ENABLE, "keyboard", out, &mut results, cx).await?;
    anyhow::ensure!(focus["focusVisible"] == true, "keyboard focus was lost");
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
    })?;
    until(
        h,
        "enable-all via keyboard",
        |v, _| {
            let m = &v.shared.lock().unwrap().settings_workspace.music_metadata;
            m.new_imports && m.history
        },
        cx,
    )
    .await?;
    super::layout::settle(h, cx).await?;
    let (enable_runs, checks) = cx.update_window(h.into(), |_, _, cx| {
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let count = |id: &str| {
            a.values
                .get(&format!("{id}-activations"))
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(0)
        };
        (count(ENABLE), count(CHECK))
    })?;
    anyhow::ensure!(
        (enable_runs, checks) == (1, 1),
        "enableAll {enable_runs}, availability {checks}"
    );
    fs::write(
        out.join("soft-actions.json"),
        serde_json::to_vec_pretty(
            &json!({"blockedWhilePolicyPending":true,"enabledAfterReply":true,"keyboardActivation":true,"tabLeavesAndShiftTabReturns":true,"enableAllRuns":enable_runs,"availabilityRuns":checks}),
        )?,
    )?;
    Ok(())
}
