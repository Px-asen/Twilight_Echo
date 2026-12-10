//! Operates one real, persisted local shortcut switch with mouse and keyboard.
use super::*;
const ID: &str = "settings-workspace-hk-local-closeWindow";

fn pose(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(c, |view, _, cx| {
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let mut p: Value = serde_json::from_str(
            audit
                .values
                .get(&format!("switch-pose-{ID}"))
                .ok_or_else(|| anyhow::anyhow!("local shortcut switch did not paint"))?,
        )?;
        p["thumbBounds"] = json!(audit.elements.get(ID).and_then(|rects| rects.first()));
        p["persisted"] = json!(
            view.runtime
                .as_ref()
                .unwrap()
                .app()
                .settings()
                .snapshot()
                .shortcut_enabled
                .get("closeWindow")
                != Some(&false)
        );
        Ok::<_, anyhow::Error>(p)
    })?
}

fn mouse(h: H, kind: &str, over: bool, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let r = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(ID)
            .and_then(|rs| rs.first())
            .ok_or_else(|| anyhow::anyhow!("no painted thumb"))?;
        let pos = if over {
            point(px(r[0] + r[2] / 2.), px(r[1] + r[3] / 2.))
        } else {
            point(px(5.), px(180.))
        };
        anyhow::ensure!(
            pos.y > px(40.) && pos.y < w.viewport_size().height,
            "button offscreen at {pos:?}"
        );
        let ev = match kind {
            "down" => PlatformInput::MouseDown(MouseDownEvent {
                position: pos,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            "up" => PlatformInput::MouseUp(MouseUpEvent {
                position: pos,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            _ => PlatformInput::MouseMove(MouseMoveEvent {
                position: pos,
                ..Default::default()
            }),
        };
        w.dispatch_event(ev, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn frames(h: H, c: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    let start = std::time::Instant::now();
    let mut rows = vec![];
    loop {
        draw(h, c)?;
        let mut p = pose(h, c)?;
        p["ms"] = json!(start.elapsed().as_millis());
        rows.push(p);
        if start.elapsed().as_millis() >= 360 {
            break;
        }
        c.background_executor()
            .timer(Duration::from_millis(8))
            .await;
    }
    Ok(rows)
}
fn tap(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    mouse(h, "move", true, c)?;
    mouse(h, "down", true, c)?;
    mouse(h, "up", true, c)
}
fn num(x: &Value, k: &str) -> f64 {
    x[k].as_f64().unwrap_or(f64::NAN)
}

pub(super) async fn run(
    h: H,
    rt: &Arc<TwilightRuntime>,
    c: &mut AsyncApp,
    out: &Path,
) -> anyhow::Result<()> {
    jump(h, "local-shortcuts", c).await?;
    mouse(h, "move", false, c)?;
    let _ = frames(h, c).await?;
    let mut data = serde_json::Map::new();
    macro_rules! take {
        ($name:expr) => {{
            let v = frames(h, c).await?;
            data.insert($name.into(), json!(&v));
            fs::write(out.join("frames.json"), serde_json::to_vec_pretty(&data)?)?;
            v
        }};
    }
    let init = pose(h, c)?;
    anyhow::ensure!(
        init["on"] == true && init["persisted"] == true && init["tier"] == 280,
        "unexpected defaults {init}"
    );
    mouse(h, "move", true, c)?;
    let hover = take!("hover");
    anyhow::ensure!(
        hover
            .iter()
            .any(|v| num(v, "width") > 40.01 && num(v, "width") < 41.99)
            && (num(hover.last().unwrap(), "width") - 42.).abs() < 0.03
    );
    mouse(h, "down", true, c)?;
    mouse(h, "move", false, c)?;
    mouse(h, "up", false, c)?;
    settle(h, c).await?;
    anyhow::ensure!(
        pose(h, c)?["persisted"] == true,
        "release outside changed the setting"
    );
    tap(h, c)?;
    let gone = take!("pointer-off");
    anyhow::ensure!(
        gone.last().unwrap()["persisted"] == false
            && gone
                .iter()
                .any(|v| num(v, "left") > 3.1 && num(v, "left") < 20.9)
    );
    tap(h, c)?;
    let on = take!("pointer-on");
    anyhow::ensure!(
        on.last().unwrap()["persisted"] == true
            && on.iter().any(|p| num(p, "knob") > 1.04)
            && num(on.last().unwrap(), "halo") >= 0.999
    );
    photo(h, c, out, "pointer-on")?;
    tap(h, c)?;
    let mut partial = None;
    for _ in 0..8 {
        draw(h, c)?;
        let p = pose(h, c)?;
        if num(&p, "left") > 3.1 && num(&p, "left") < 20.9 {
            partial = Some(p);
            break;
        }
        c.background_executor()
            .timer(Duration::from_millis(8))
            .await;
    }
    data.insert(
        "reversed-from".into(),
        partial.ok_or_else(|| anyhow::anyhow!("no intermediate thumb before reversal"))?,
    );
    tap(h, c)?;
    let rev = take!("reversal");
    anyhow::ensure!(
        rev.last().unwrap()["on"] == true && (num(rev.last().unwrap(), "left") - 21.).abs() < 0.02
    );
    mouse(h, "move", false, c)?;
    stroke(h, "tab", c)?;
    stroke(h, "shift-tab", c)?;
    settle(h, c).await?;
    anyhow::ensure!(
        pose(h, c)?["focus"] == true,
        "keyboard did not focus original switch"
    );
    stroke(h, "space", c)?;
    let key = take!("keyboard-off");
    anyhow::ensure!(
        key.last().unwrap()["persisted"] == false
            && key
                .iter()
                .filter(|p| p["on"] == false)
                .all(|p| (num(p, "left") - 3.).abs() < 0.01)
    );
    photo(h, c, out, "keyboard-focus")?;
    stroke(h, "space", c)?;
    let key_on = take!("keyboard-on");
    let keyboard_activation_ok = key_on.iter().any(|p| num(p, "knob") > 1.04)
        && key_on
            .iter()
            .filter(|p| p["on"] == true)
            .all(|p| (num(p, "left") - 21.).abs() < 0.01);
    stroke(h, "space", c)?;
    let _ = frames(h, c).await?;
    for (name, tier, pref) in [
        ("reduced", 120, twilight_core::MotionPreference::Reduced),
        ("off", 0, twilight_core::MotionPreference::Off),
    ] {
        rt.app().update_settings(|s| s.motion_preference = pref)?;
        h.update(c, |v, _, cx| {
            v.apply_theme_and_menu(
                twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,
                twilight_theme::ThemeMode::Light,
                false,
                cx,
            );
            v.refresh_settings_projection();
            cx.notify();
        })?;
        settle(h, c).await?;
        tap(h, c)?;
        let result = take!(name);
        let on = tier != 0;
        anyhow::ensure!(
            result.last().unwrap()["persisted"] == on && result.last().unwrap()["tier"] == tier,
            "{name}: {:?}",
            result.last()
        );
        anyhow::ensure!(
            result
                .iter()
                .filter(|v| v["on"] == on)
                .all(|v| num(v, "width") == 40.
                    && num(v, "knob") == 1.
                    && (num(v, "left") - if on { 21. } else { 3. }).abs() < 0.01)
        );
    }
    anyhow::ensure!(
        keyboard_activation_ok,
        "keyboard ON must snap position while retaining its active keyframe"
    );
    // This caller used to render a static switch rather than the settings-page control.
    rt.app()
        .update_settings(|s| s.motion_preference = twilight_core::MotionPreference::Full)?;
    h.update(c, |v, _, cx| {
        v.apply_theme_and_menu(
            twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,
            twilight_theme::ThemeMode::Light,
            false,
            cx,
        );
        v.refresh_settings_projection();
        v.shared.lock().unwrap().settings_workspace.active_section = SettingsSectionKey::Lyrics;
        cx.notify();
    })?;
    jump(h, "lyrics-fallback", c).await?;
    let original = rt.app().settings().snapshot().online_lyrics_fallback;
    click(h, "lyrics-online-fallback", c)?;
    let mut lyrics_frames = Vec::new();
    let start = std::time::Instant::now();
    while start.elapsed().as_millis() < 380 {
        draw(h, c)?;
        let p = c
            .update(|cx| {
                cx.global::<twilight_ui::audit::NativeUiAudit>()
                    .values
                    .get("switch-pose-lyrics-online-fallback")
                    .cloned()
            })
            .ok_or_else(|| anyhow::anyhow!("lyrics did not use the settings switch"))?;
        lyrics_frames.push(serde_json::from_str::<Value>(&p)?);
        c.background_executor()
            .timer(Duration::from_millis(10))
            .await;
    }
    anyhow::ensure!(
        rt.app().settings().snapshot().online_lyrics_fallback != original
            && lyrics_frames
                .iter()
                .any(|v| num(v, "left") > 3.1 && num(v, "left") < 20.9),
        "lyrics option did not commit and slide"
    );
    photo(h, c, out, "lyrics-fallback")?;
    click(h, "lyrics-online-fallback", c)?;
    settle(h, c).await?;
    anyhow::ensure!(rt.app().settings().snapshot().online_lyrics_fallback == original);
    data.insert("lyrics-fallback".into(), json!(lyrics_frames));
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"initial":init,"mouseCancellation":true,"sourceGeometry":[40,22,3,16,18],"series":data}),
        )?,
    )?;
    Ok(())
}
