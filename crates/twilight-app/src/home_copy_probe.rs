//! Live home copy geometry, with the same track/tone/navigation as Electron.
use super::*;
use appearance_controller::Event;
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: gpui::point(px(630.), px(15.)),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    shot(h, out, &format!("gpui-{name}"), cx)?;
    let state=h.update(cx,|app,_,cx| {
        let shell=app.shell.read(cx);
        let marks=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let text_layout=cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("home-hero-title-layout").and_then(|value|serde_json::from_str::<serde_json::Value>(value).ok());
        let card=marks.get("appearance-local-home-card").map(|boxes|boxes.iter().map(|b|[b[0]-1.,b[1]-1.,b[2]+2.,b[3]+2.]).collect::<Vec<_>>());
        json!({"name":name,"tone":cx.global::<ActiveThemeState>().tone,"menuOpen":shell.model.menu_open,"mode":shell.model.player_bar_mode,"textLayout":text_layout,
            "copy":marks.get("home-hero-copy"),"copyChildren":marks.get("home-hero-copy-children"),"title":marks.get("home-hero-title-bounds"),"play":marks.get("appearance-local-home-play"),"shuffle":marks.get("home-hero-shuffle-bounds"),"card":card,"cardPaddingBox":marks.get("appearance-local-home-card")})
    })?;
    anyhow::ensure!(
        state["mode"] == "standard",
        "home fixture chrome differs: {state}"
    );
    let play = state["play"][0]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("home play button not painted"))?;
    anyhow::ensure!(
        (play[2].as_f64().unwrap() - 92.).abs() < 1.1
            && (play[3].as_f64().unwrap() - 44.).abs() < 1.1,
        "home play geometry differs: {play:?}"
    );
    Ok(state)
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
            let hwnd = h.update(cx, |_, w, _| {
                crate::capture::extract_window_hwnd(w).unwrap().0 as usize
            })?;
            cx.background_executor()
                .spawn(async move {
                    super::super::settings_navigation_probe::size_hidden(hwnd, 1264, 727)
                })
                .await?;
            h.update(cx, |app, _, cx| app.set_active_tool(None, cx))?;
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
                frame(h, cx).await?;
                for open in [true, false] {
                    if h.update(cx, |app, _, cx| app.shell.read(cx).model.menu_open)? != open {
                        h.update(cx, |app, _, _| {
                            push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu))
                        })?;
                    }
                    frame(h, cx).await?;
                    frame(h, cx).await?;
                    let name = format!("{tone}-{}", if open { "navigation" } else { "wide" });
                    let state = capture(h, &out, &name, cx)?;
                    anyhow::ensure!(
                        state["menuOpen"] == open,
                        "home sidebar did not change: {state}"
                    );
                    records.push(state);
                }
            }
            h.update(cx, |app, _, cx| {
                push_event(
                    &app.event_queue,
                    AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                        AppearanceSettingsCommand::SetThemeMode("pureWhite".into()),
                    )),
                );
                if !app.shell.read(cx).model.menu_open {
                    push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu));
                }
            })?;
            frame(h, cx).await?;
            let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
                "../../../scripts/fixtures/gpui-home-copy-cases.json"
            ))?;
            let rows: Vec<serde_json::Value> = serde_json::from_str(include_str!(
                "../../../scripts/fixtures/catalog-table-tracks.json"
            ))?;
            let queue = rows
                .iter()
                .map(|row| twilight_core::twilight_db::queue::QueueInsertItem {
                    track_id: row[0].as_str().unwrap().into(),
                    snapshot_json: None,
                })
                .collect::<Vec<_>>();
            for case in cases {
                twilight_core::twilight_db::library::patch_track(
                    rt.app().db(),
                    "a1",
                    &twilight_core::twilight_db::library::TrackPatch {
                        title: Some(case["title"].as_str().unwrap().into()),
                        artist: Some(case["artist"].as_str().unwrap().into()),
                        album: Some(case["album"].as_str().unwrap().into()),
                        ..Default::default()
                    },
                )?;
                rt.app().playback().load_tracks(
                    &queue,
                    0,
                    twilight_core::PlaybackOrderMode::ListLoop,
                    "library",
                    false,
                )?;
                h.update(cx, |app, _, cx| app.refresh_library(cx))?;
                frame(h, cx).await?;
                frame(h, cx).await?;
                let mut state = capture(h, &out, case["id"].as_str().unwrap(), cx)?;
                state["input"] = case;
                let height = state["title"][0][3]
                    .as_f64()
                    .ok_or_else(|| anyhow::anyhow!("title bounds missing"))?;
                anyhow::ensure!(
                    (height - 76.16).abs() < 1.5,
                    "long home title must fill two lines: {state}"
                );
                records.push(state);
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
            let _ = shot(h, &out, "failure-home-copy", cx);
        }
        *done.lock().unwrap() = Some(result);
        cx.update(|cx| cx.quit());
    })
    .detach();
}
