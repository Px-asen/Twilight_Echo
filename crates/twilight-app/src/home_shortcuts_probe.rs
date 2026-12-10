//! Actual native library shortcut input and responsive geometry.
use super::super::lyrics_settings_probe::key;
use super::*;
use appearance_controller::Event;
use gpui::point;
use twilight_pages::local_pages::{LocalPageRoute, LocalPagesAction};
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

pub(super) fn move_to(h: H, id: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let p = if let Some(id) = id {
            let b = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|v| v.first())
                .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
            point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.))
        } else {
            point(px(300.), px(15.))
        };
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    h.update(cx,|app,w,cx| {
        let model=&app.local_pages.read(cx).model;
        let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let cards=["fig-tracks","fig-albums","fig-artists"].map(|id|json!({"id":id,"bounds":audit.elements.get(id),"state":audit.values.get(id).and_then(|s|serde_json::from_str::<serde_json::Value>(s).ok())}));
        json!({"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"route":format!("{:?}",model.route),"display":format!("{:?}",model.song_display_mode),"scroll":app.local_pages.read(cx).home_scroll_observation(),"cards":cards})
    }).map_err(Into::into)
}
fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    shot(h, out, &format!("gpui-{name}"), cx)?;
    let mut s = state(h, cx)?;
    s["name"] = json!(name);
    fs::write(
        out.join(format!("native-{name}.json")),
        serde_json::to_vec_pretty(&s)?,
    )?;
    Ok(s)
}
pub(super) async fn resize(h: H, width: i32, height: i32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let hwnd = h.update(cx, |_, w, _| {
        crate::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor().spawn(async move {super::super::settings_navigation_probe::size_hidden(hwnd,width,height)}).await?;
    frame(h, cx).await
}
async fn focus_card(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..80 {
        key(h, "tab", cx)?;
        cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        if state(h, cx)?["cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == id && c["state"]["focused"] == true)
        {
            return Ok(());
        }
    }
    anyhow::bail!("Tab never reached {id}: {}", state(h, cx)?)
}

pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let result = async {
            resize(h, 1264, 727, cx).await?;
            h.update(cx, |app, _, cx| {
                app.set_active_tool(None, cx);
                if !app.shell.read(cx).model.menu_open {
                    push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu));
                }
            })?;
            frame(h, cx).await?;
            let mut records = Vec::new();
            for tone in ["pureWhite", "dark"] {
                h.update(cx, |app, _, _| {
                    push_event(
                        &app.event_queue,
                        AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                            AppearanceSettingsCommand::SetThemeMode(tone.into()),
                        )),
                    )
                })?;
                move_to(h, None, cx)?;
                frame(h, cx).await?;
                frame(h, cx).await?;
                records.push(capture(h, &out, &format!("{tone}-normal"), cx)?);
                move_to(h, Some("fig-albums"), cx)?;
                frame(h, cx).await?;
                frame(h, cx).await?;
                let hovered = capture(h, &out, &format!("{tone}-hover"), cx)?;
                anyhow::ensure!(
                    hovered["cards"][1]["state"]["hovered"] == true,
                    "hover missing: {hovered}"
                );
                records.push(hovered);
            }
            h.update(cx, |app, _, _| {
                push_event(
                    &app.event_queue,
                    AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                        AppearanceSettingsCommand::SetThemeMode("pureWhite".into()),
                    )),
                )
            })?;
            move_to(h, None, cx)?;
            frame(h, cx).await?;
            focus_card(h, "fig-albums", cx).await?;
            frame(h, cx).await?;
            records.push(capture(h, &out, "keyboard-focus", cx)?);
            key(h, "enter", cx)?;
            frame(h, cx).await?;
            let keyboard_route = state(h, cx)?;
            anyhow::ensure!(
                keyboard_route["route"] == "SongList" && keyboard_route["display"] == "AlbumGrid",
                "keyboard navigation failed: {keyboard_route}"
            );
            records.push(json!({"name":"keyboard-route","route":keyboard_route}));
            h.update(cx, |app, _, _| {
                push_event(
                    &app.event_queue,
                    AppEvent::Local(LocalPagesAction::NavigateRoute(LocalPageRoute::Home)),
                )
            })?;
            frame(h, cx).await?;
            h.update(cx, |app, _, cx| {
                if app.shell.read(cx).model.menu_open {
                    push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu))
                }
            })?;
            frame(h, cx).await?;
            for width in [860, 700, 600] {
                resize(h, width, 900, cx).await?;
                move_to(h, None, cx)?;
                cx.update_window(h.into(), |_, w, cx| {
                    let y = cx.global::<twilight_ui::audit::NativeUiAudit>().elements["fig-tracks"]
                        [0][1];
                    w.dispatch_event(
                        gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                            position: point(px(width as f32 / 2.), px(400.)),
                            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(80. - y))),
                            ..Default::default()
                        }),
                        cx,
                    );
                })?;
                frame(h, cx).await?;
                frame(h, cx).await?;
                let s = capture(h, &out, &format!("width-{width}"), cx)?;
                anyhow::ensure!(
                    s["cards"][0]["state"]["stacked"] == json!(width == 600),
                    "responsive rows wrong: {s}"
                );
                records.push(s);
            }
            resize(h, 1264, 727, cx).await?;
            h.update(cx, |app, _, cx| {
                if !app.shell.read(cx).model.menu_open {
                    push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu))
                }
            })?;
            frame(h, cx).await?;
            for (id, mode) in [
                ("fig-tracks", "Table"),
                ("fig-albums", "AlbumGrid"),
                ("fig-artists", "ArtistGrid"),
            ] {
                cx.update_window(h.into(), |_, w, cx| {
                    w.dispatch_event(
                        gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                            position: point(px(800.), px(400.)),
                            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(5000.))),
                            ..Default::default()
                        }),
                        cx,
                    )
                })?;
                frame(h, cx).await?;
                click(h, id, cx)?;
                frame(h, cx).await?;
                let s = state(h, cx)?;
                anyhow::ensure!(
                    s["route"] == "SongList" && s["display"] == mode,
                    "{id} route failed: {s}"
                );
                records.push(json!({"name":format!("route-{id}"),"route":s}));
                h.update(cx, |app, _, _| {
                    push_event(
                        &app.event_queue,
                        AppEvent::Local(LocalPagesAction::NavigateRoute(LocalPageRoute::Home)),
                    )
                })?;
                frame(h, cx).await?;
            }
            fs::write(
                out.join("receipt.json"),
                serde_json::to_vec_pretty(&json!({"hidden":true,"records":records}))?,
            )?;
            cx.update_window(h.into(), |_, w, _| w.remove_window())?;
            rt.app().prepare_shutdown()?;
            Ok::<_, anyhow::Error>(())
        }
        .await;
        if result.is_err() {
            let _ = shot(h, &out, "failure-home-shortcuts", cx);
        }
        *done.lock().unwrap() = Some(result);
        cx.update(|cx| cx.quit());
    })
    .detach();
}
