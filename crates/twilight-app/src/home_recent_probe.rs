//! Recently added actual GPU frames and real library queue dispatch.
use super::home_shortcuts_probe::{move_to, resize};
use super::*;
use appearance_controller::Event;
use anyhow::Context as _;
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    h.update(cx,|app,w,cx|{
        let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let cards=(0..6).map(|i|{
            let id=format!("home-recent-{i}");
            json!({"card":a.elements.get(&id),"cover":a.elements.get(&format!("{id}-cover")),"name":a.elements.get(&format!("{id}-name")),"artist":a.elements.get(&format!("{id}-artist")),"state":a.values.get(&format!("{id}-cover")).and_then(|s|serde_json::from_str::<serde_json::Value>(s).ok())})
        }).collect::<Vec<_>>();
        json!({"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"section":a.elements.get("home-recent-section"),"more":a.elements.get("home-all-songs-pill"),"cards":cards,"route":format!("{:?}",app.local_pages.read(cx).model.route),"display":format!("{:?}",app.local_pages.read(cx).model.song_display_mode)})
    }).map_err(Into::into)
}
async fn align(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let y =
            cx.global::<twilight_ui::audit::NativeUiAudit>().elements["home-recent-section"][0][1];
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(w.viewport_size().width / 2., px(350.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(80. - y))),
                ..Default::default()
            }),
            cx,
        );
    })?;
    frame(h, cx).await
}
async fn align_reference(h: H, name: &str, references: &serde_json::Value, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    let before = state(h,cx)?;
    let target = references["records"].as_array().context("reference records")?.iter()
        .find(|r|r["name"]==name).context("reference case")?["state"]["cards"][0]["cover"]["rect"][1]
        .as_f64().context("reference cover origin")?;
    let origin=before["cards"][0]["cover"][0][1].as_f64().context("native cover origin")?;
    let delta=(target-origin) as f32;
    let scroll_before=h.update(cx,|app,_,cx|json!(app.local_pages.read(cx).home_scroll_observation()))?;
    cx.update_window(h.into(),|_,w,cx|{
        w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent {
            position:gpui::point(w.viewport_size().width/2.,px(350.)),
            delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(delta))),..Default::default()
        }),cx);
    })?;
    // Scroll carries a pointer position and may update hover on the newly exposed
    // row. Restore the off-card pointer exactly as the original capture does.
    move_to(h,None,cx)?;
    frame(h,cx).await?;
    let after=state(h,cx)?;
    let scroll_after=h.update(cx,|app,_,cx|json!(app.local_pages.read(cx).home_scroll_observation()))?;
    anyhow::ensure!((after["cards"][0]["cover"][0][1].as_f64().unwrap()-target).abs()<0.002,"reference framing {name}: {after}");
    Ok(json!({"name":name,"purpose":"Match original viewport subpixel scroll phase only; product layout is unchanged", "targetFirstCoverY":target,"inputScrollDeltaY":delta,"scrollBefore":scroll_before,"scrollAfter":scroll_after,"before":before,"after":after}))
}
fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    shot(h, out, &format!("gpui-{name}"), cx)?;
    let mut s = state(h, cx)?;
    s["name"] = json!(name);
    if name.ends_with("-normal") || name.starts_with("width-") {
        anyhow::ensure!(s["cards"].as_array().unwrap().iter().all(|c|c["state"]["hovered"]==false && c["state"]["zoom"]==0. && c["state"]["offset"]==0.),"neutral capture retained hover: {s}");
    }
    anyhow::ensure!(
        s["cards"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["state"]["loaded"] == true),
        "cover data incomplete: {s}"
    );
    let ids = s["cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["state"]["track"].as_str().unwrap())
        .collect::<Vec<_>>();
    anyhow::ensure!(
        ids == ["a12", "a11", "a10", "a9", "a8", "a7"],
        "recent order {ids:?}"
    );
    fs::write(
        out.join(format!("native-{name}.json")),
        serde_json::to_vec_pretty(&s)?,
    )?;
    Ok(s)
}
fn queue(rt: &TwilightRuntime) -> anyhow::Result<serde_json::Value> {
    let snapshot = rt.app().playback().snapshot();
    let queue = snapshot
        .window
        .ok_or_else(|| anyhow::anyhow!("missing playback queue"))?
        .queue;
    let page =
        twilight_core::twilight_db::queue::read_queue_page(rt.app().db(), &queue.id, 0, 100)?;
    Ok(
        json!({"ids":page.items.into_iter().map(|r|r.track_id).collect::<Vec<_>>(),"index":queue.index,"backend":rt.app().settings().snapshot().audio_output}),
    )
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
            let references=std::env::var_os("TWILIGHT_GPUI_HOME_RECENT_REFERENCE").map(|p|fs::read(p).and_then(|bytes|serde_json::from_slice::<serde_json::Value>(&bytes).map_err(std::io::Error::other))).transpose()?;
            let mut framing=Vec::new();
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
                align(h, cx).await?;
                move_to(h, None, cx)?;
                frame(h, cx).await?;
                if let Some(reference)=&references {framing.push(align_reference(h,&format!("{tone}-normal"),reference,cx).await?);}
                records.push(capture(h, &out, &format!("{tone}-normal"), cx)?);
                move_to(h, Some("home-recent-1"), cx)?;
                frame(h, cx).await?;
                frame(h, cx).await?;
                records.push(capture(h, &out, &format!("{tone}-hover"), cx)?);
            }
            h.update(cx, |app, _, cx| {
                push_event(
                    &app.event_queue,
                    AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                        AppearanceSettingsCommand::SetThemeMode("pureWhite".into()),
                    )),
                );
                if app.shell.read(cx).model.menu_open {
                    push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu));
                }
            })?;
            frame(h, cx).await?;
            for width in [1264, 860, 700, 500] {
                resize(h, width, 900, cx).await?;
                align(h, cx).await?;
                move_to(h, None, cx)?;
                frame(h, cx).await?;
                if let Some(reference)=&references {framing.push(align_reference(h,&format!("width-{width}"),reference,cx).await?);}
                records.push(capture(h, &out, &format!("width-{width}"), cx)?);
            }
            resize(h, 1264, 727, cx).await?;
            align(h, cx).await?;
            click(h, "home-recent-1", cx)?;
            let mut playback = serde_json::Value::Null;
            for _ in 0..20 {
                frame(h, cx).await?;
                if let Ok(q) = queue(&rt) {
                    if q["ids"][q["index"].as_u64().unwrap() as usize] == "a11" {
                        playback = q;
                        break;
                    }
                }
            }
            let expected = (1..=12).map(|i| format!("a{i}")).collect::<Vec<_>>();
            anyhow::ensure!(
                playback["ids"] == json!(expected) && playback["index"] == 10,
                "recent query playback {playback}"
            );
            records.push(json!({"name":"click-playback","queue":playback}));
            move_to(h, None, cx)?;
            for _ in 0..80 {
                super::super::lyrics_settings_probe::key(h, "tab", cx)?;
                cx.update_window(h.into(), |_, w, cx| {
                    w.refresh();
                    w.draw(cx).clear(cx);
                })?;
                if state(h, cx)?["cards"][2]["state"]["focused"] == true {
                    break;
                }
            }
            frame(h, cx).await?;
            let focused = capture(h, &out, "keyboard-focus", cx)?;
            anyhow::ensure!(
                focused["cards"][2]["state"]["focused"] == true
                    && focused["cards"][2]["state"]["reveal"] == 1.,
                "keyboard recent focus {focused}"
            );
            records.push(focused);
            super::super::lyrics_settings_probe::key(h, "enter", cx)?;
            let mut keyboard_queue = serde_json::Value::Null;
            for _ in 0..20 {
                frame(h, cx).await?;
                if let Ok(q) = queue(&rt) {
                    if q["ids"][q["index"].as_u64().unwrap() as usize] == "a10" {
                        keyboard_queue = q;
                        break;
                    }
                }
            }
            anyhow::ensure!(
                keyboard_queue["ids"] == json!(expected) && keyboard_queue["index"] == 9,
                "keyboard recent queue {keyboard_queue}"
            );
            records.push(json!({"name":"keyboard-playback","queue":keyboard_queue}));
            h.update(cx, |app, _, _| {
                push_event(
                    &app.event_queue,
                    AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                        AppearanceSettingsCommand::SetMotionPreference("reduced".into()),
                    )),
                )
            })?;
            frame(h, cx).await?;
            move_to(h, Some("home-recent-1"), cx)?;
            frame(h, cx).await?;
            let reduced = capture(h, &out, "reduced-motion-hover", cx)?;
            anyhow::ensure!(
                reduced["cards"][1]["state"]["offset"] == 0.
                    && reduced["cards"][1]["state"]["reveal"] == 1.,
                "reduced motion {reduced}"
            );
            records.push(reduced);
            click(h, "home-all-songs-pill", cx)?;
            frame(h, cx).await?;
            let route = state(h, cx)?;
            anyhow::ensure!(
                route["route"] == "SongList" && route["display"] == "Table",
                "all songs route {route}"
            );
            records.push(json!({"name":"all-songs-route","route":route}));
            fs::write(
                out.join("receipt.json"),
                serde_json::to_vec_pretty(&json!({"hidden":true,"records":records,"framing":framing}))?,
            )?;
            cx.update_window(h.into(), |_, w, _| w.remove_window())?;
            rt.app().prepare_shutdown()?;
            Ok::<_, anyhow::Error>(())
        }
        .await;
        if result.is_err() {
            let _ = shot(h, &out, "failure-home-recent", cx);
        }
        *done.lock().unwrap() = Some(result);
        cx.update(|cx| cx.quit());
    })
    .detach();
}
