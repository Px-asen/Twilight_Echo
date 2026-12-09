use super::*;
use twilight_ui::workspaces::settings_workspace::UpdatesSettingsCommand as Command;

fn state(id: &str, c: &mut AsyncApp) -> Value {
    c.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .values
            .get(id)
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default()
    })
}
fn pointer(h: H, id: &str, kind: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, c| -> anyhow::Result<()> {
        let b = c
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|b| b.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
        let p = if kind == "out" {
            point(px(12.), px(12.))
        } else {
            point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.))
        };
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            c,
        );
        if kind == "down" {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
        }
        if kind == "out" {
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
        }
        Ok(())
    })??;
    Ok(())
}
fn shot(h: H, c: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, _| -> anyhow::Result<()> {
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok(())
    })??;
    Ok(())
}
async fn settle(h: H, c: &mut AsyncApp, ms: u64) -> anyhow::Result<()> {
    c.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
    draw(h, c)?;
    Ok(())
}
async fn bottom(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    draw(h, c)?;
    c.update_window(h.into(), |_, w, c| {
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(760.), px(410.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-10000.))),
                ..Default::default()
            }),
            c,
        )
    })?;
    settle(h, c, 100).await
}
fn setting(h: H, rt: &TwilightRuntime, mode: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    rt.app().update_settings(|s| {
        s.motion_preference = match mode {
            "reduced" => twilight_core::MotionPreference::Reduced,
            "off" => twilight_core::MotionPreference::Off,
            _ => twilight_core::MotionPreference::Full,
        }
    })?;
    h.update(c, |a, _, cx| {
        a.sync_shell_chrome(cx);
        a.refresh_settings_projection();
    })?;
    Ok(())
}
fn take_command(h: H, c: &mut AsyncApp) -> anyhow::Result<Vec<String>> {
    h.update(c, |a, _, _| {
        let mut out = vec![];
        a.event_queue.lock().unwrap().retain(|event| {
            if let AppEvent::SettingsDomainEvent(
                super::super::super::settings_controller::Event::Updates(command),
            ) = event
            {
                match command {
                    Command::OpenUrl(url) => {
                        out.push(url.clone());
                        return false;
                    }
                    Command::ExportAudioDiagnostics => {
                        out.push("diagnostics".into());
                        return false;
                    }
                    _ => {}
                }
            }
            true
        });
        out
    })
    .map_err(Into::into)
}
pub(super) async fn run(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    c: &mut AsyncApp,
) -> anyhow::Result<()> {
    setting(h, rt, "full", c)?;
    let observation = super::super::app_update_probe::snapshot(false);
    c.update(|cx| SessionContext::new(Some(rt.clone()), None, observation.clone()).publish(cx));
    h.update(c, |a, w, c| {
        a.set_active_tool(Some(TitleBarTool::Settings), c);
        a.shared.lock().unwrap().settings_workspace.active_section = SettingsSectionKey::Updates;
        super::super::super::settings_controller::project_update_snapshot(
            &observation,
            &mut a.shared.lock().unwrap().settings_workspace.updates,
        );
        crate::capture::present_motion_fixture(w, 1264., 1050.)
    })??;
    super::super::super::navigation_motion_probe::resize(h, 1264., 1050., c).await?;
    settle(h, c, 120).await?;
    bottom(h, c).await?;
    let mut modes = serde_json::Map::new();
    for mode in ["full", "reduced", "off"] {
        setting(h, rt, mode, c)?;
        let mut controls = serde_json::Map::new();
        for id in [
            "settings-updates-sponsor-btn",
            "settings-updates-sponsor-list-btn",
            "about-github",
            "about-changelog",
            "about-credits",
        ] {
            pointer(h, id, "out", c)?;
            settle(h, c, 200).await?;
            pointer(h, id, "hover", c)?;
            let mut hover = vec![];
            let started = std::time::Instant::now();
            loop {
                draw(h, c)?;
                hover.push(state(id, c));
                if started.elapsed() >= Duration::from_millis(200) { break; }
                settle(h, c, 10).await?;
            }
            anyhow::ensure!(
                hover.last().unwrap()["lift"] == 1. && hover.last().unwrap()["hover"] == 1.,
                "{id} hover not settled"
            );
            if mode == "full" {
                anyhow::ensure!(
                    hover
                        .iter()
                        .any(|s| s["lift"].as_f64().is_some_and(|v| v > 0. && v < 1.)),
                    "{id} missing lift motion"
                );
            } else {
                anyhow::ensure!(
                    hover.iter().all(|s| s["lift"] == 1.),
                    "{id} {mode} lift must snap"
                );
            }
            pointer(h, id, "down", c)?;
            let mut press = vec![];
            let started = std::time::Instant::now();
            loop {
                draw(h, c)?;
                press.push(state(id, c));
                if started.elapsed() >= Duration::from_millis(160) { break; }
                settle(h, c, 10).await?;
            }
            anyhow::ensure!(
                (press.last().unwrap()["opacity"].as_f64().unwrap() - 0.8).abs() < 0.001,
                "{id} press missing"
            );
            pointer(h, id, "out", c)?;
            settle(h, c, 180).await?;
            controls.insert(id.into(), json!({"hover":hover,"press":press}));
        }
        shot(h, c, out, mode)?;
        modes.insert(mode.into(), json!(controls));
    }
    for (id, expected) in [
        ("settings-updates-export-diag-btn", "diagnostics"),
        ("about-github", "https://github.com/Px-asen/Twilight_Echo"),
        (
            "about-changelog",
            "https://github.com/Px-asen/Twilight_Echo/releases",
        ),
        ("about-credits", "https://twilightecho.com"),
    ] {
        click(h, id, c).await?;
        anyhow::ensure!(take_command(h, c)? == [expected], "{id} pointer action");
        key(h, "enter", c)?;
        anyhow::ensure!(take_command(h, c)? == [expected], "{id} Enter action");
        key(h, "space", c)?;
        anyhow::ensure!(take_command(h, c)? == [expected], "{id} Space action");
    }
    for (id, expected) in [
        ("settings-updates-sponsor-btn", "about-sponsor"),
        ("settings-updates-sponsor-list-btn", "about-list"),
        ("settings-updates-qq-btn", "about-qq"),
    ] {
        click(h, id, c).await?;
        settle(h, c, 100).await?;
        anyhow::ensure!(draw(h, c)?["id"] == expected, "{id} did not open");
        key(h, "escape", c)?;
        settle(h, c, 100).await?;
        key(h, "space", c)?;
        settle(h, c, 100).await?;
        anyhow::ensure!(
            draw(h, c)?["id"] == expected,
            "{id} focus return/Space failed"
        );
        key(h, "escape", c)?;
        settle(h, c, 100).await?;
    }
    h.update(c, |a, _, cx| {
        a.apply_theme_and_menu(
            twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,
            twilight_theme::ThemeMode::Dark,
            false,
            cx,
        );
        a.sync_shell_chrome(cx);
    })?;
    settle(h, c, 100).await?;
    bottom(h, c).await?;
    shot(h, c, out, "dark")?;
    h.update(c, |a, _, cx| {
        a.apply_theme_and_menu(
            twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,
            twilight_theme::ThemeMode::Light,
            false,
            cx,
        );
        a.sync_shell_chrome(cx);
    })?;
    super::super::super::navigation_motion_probe::resize(h, 700., 850., c).await?;
    draw(h, c)?;
    c.update_window(h.into(), |_, w, c| {
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(400.), px(410.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-10000.))),
                ..Default::default()
            }),
            c,
        )
    })?;
    settle(h, c, 150).await?;
    shot(h, c, out, "narrow")?;
    let layout = c.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .iter()
            .filter(|(id, _)| {
                [
                    "about-project-links",
                    "about-support-card",
                    "about-github",
                    "about-changelog",
                    "about-credits",
                ]
                .contains(&id.as_str())
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<std::collections::BTreeMap<_, _>>()
    });
    anyhow::ensure!(
        layout["about-github"][0][1] < layout["about-changelog"][0][1]
            && layout["about-changelog"][0][1] < layout["about-credits"][0][1],
        "narrow links did not stack"
    );
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"modes":modes,"linkActions":true,"dialogFocusReturn":true,"narrow":layout}),
        )?,
    )?;
    Ok(())
}
