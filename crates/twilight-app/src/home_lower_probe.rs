//! Dashboard ranks, real statistics, calendar navigation and album query playback.
use super::home_shortcuts_probe::{move_to, resize};
use super::*;
use appearance_controller::Event;
use gpui::point;
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;
fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    h.update(cx,|app,w,cx|{
        let a=cx.global::<twilight_ui::audit::NativeUiAudit>();let m=&app.local_pages.read(cx).model;
        json!({"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"shelves":m.home_shelves,"active":app.shell.read(cx).model.active_page_id,"elements":a.elements.iter().filter(|(k,_)|k.starts_with("home-")).collect::<std::collections::BTreeMap<_,_>>(),"values":a.values.iter().filter(|(k,_)|k.starts_with("home-gallery-")||k.starts_with("home-all-songs")||k.starts_with("home-footprint-recent")).collect::<std::collections::BTreeMap<_,_>>()})
    }).map_err(Into::into)
}
async fn align(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..3 {
        cx.update_window(h.into(), |_, w, cx| {
            let y = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|b| b.first())
                .ok_or_else(|| anyhow::anyhow!("missing {id}"))?[1];
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: point(w.viewport_size().width / 2., px(350.)),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), px(80. - y))),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
        frame(h, cx).await?;
    }
    Ok(())
}
async fn capture(
    h: H,
    out: &Path,
    name: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    cx.update(|cx| {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .retain(|key, _| !key.starts_with("home-calendar-2026-"));
    });
    frame(h, cx).await?;
    shot(h, out, &format!("gpui-{name}"), cx)?;
    let mut s = state(h, cx)?;
    s["name"] = json!(name);
    fs::write(
        out.join(format!("native-{name}.json")),
        serde_json::to_vec_pretty(&s)?,
    )?;
    Ok(s)
}
fn queue(rt: &TwilightRuntime) -> anyhow::Result<serde_json::Value> {
    let q = rt
        .app()
        .playback()
        .snapshot()
        .window
        .ok_or_else(|| anyhow::anyhow!("no queue"))?
        .queue;
    let p = twilight_core::twilight_db::queue::read_queue_page(rt.app().db(), &q.id, 0, 100)?;
    Ok(json!({"ids":p.items.into_iter().map(|r|r.track_id).collect::<Vec<_>>(),"index":q.index}))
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
            resize(h, 1264, 900, cx).await?;
            h.update(cx, |app, _, cx| {
                app.set_active_tool(None, cx);
                if app.shell.read(cx).model.menu_open {
                    push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu));
                }
            })?;
            frame(h, cx).await?;
            let mut records = Vec::new();
            align(h, "home-footprint-grid", cx).await?;
            move_to(h, None, cx)?;
            records.push(capture(h, &out, "fallback", cx).await?);
            for (id, seconds, plays, day) in [
                ("a12", 5400., 3, "2026-11-25"),
                ("a3", 4800., 2, "2026-11-23"),
                ("a2", 1800., 9, "2026-10-18"),
                ("a1", 360., 4, "2026-11-25"),
            ] {
                let t = twilight_core::twilight_db::library::get_track_by_id(rt.app().db(), id)?
                    .unwrap();
                let stamp = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")?
                    .and_hms_opt(4, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp_millis();
                rt.app().stats().record_playback_event(
                    &twilight_core::ListeningEventInput {
                        stat_key: format!("record:{id}"),
                        title: t.title,
                        artist: t.artist,
                        cover: None,
                        cover_source: None,
                        day_key: Some(day.into()),
                        delta_seconds: seconds,
                        delta_plays: plays,
                        delta_skips: 0,
                        delta_completions: 0,
                        played_at_ms: Some(stamp),
                    },
                    "local",
                    id,
                    None,
                )?;
            }
            for _ in 0..40 {
                frame(h, cx).await?;
                if state(h, cx)?["shelves"]["rank"][0]["track_id"] == "a12"
                    || h.update(cx, |app, _, cx| {
                        app.local_pages
                            .read(cx)
                            .model
                            .home_shelves
                            .rank
                            .first()
                            .and_then(|r| r.track_id.as_deref())
                            == Some("a12")
                    })?
                {
                    break;
                }
            }
            let ranks = h.update(cx, |app, _, cx| {
                app.local_pages
                    .read(cx)
                    .model
                    .home_shelves
                    .rank
                    .iter()
                    .filter_map(|r| r.track_id.clone())
                    .collect::<Vec<_>>()
            })?;
            anyhow::ensure!(
                ranks == ["a12", "a3", "a2", "a1"],
                "real stats rank {ranks:?}"
            );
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
                align(h, "home-footprint-grid", cx).await?;
                move_to(h, None, cx)?;
                records.push(capture(h, &out, &format!("{tone}-footprint"), cx).await?);
                move_to(h, Some("home-rank-1"), cx)?;
                records.push(capture(h, &out, &format!("{tone}-rank-hover"), cx).await?);
                align(h, "home-gallery-grid", cx).await?;
                move_to(h, None, cx)?;
                records.push(capture(h, &out, &format!("{tone}-albums"), cx).await?);
                move_to(h, Some("home-gallery-1"), cx)?;
                frame(h, cx).await?;
                records.push(capture(h, &out, &format!("{tone}-album-hover"), cx).await?);
            }
            h.update(cx, |app, _, _| {
                push_event(
                    &app.event_queue,
                    AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                        AppearanceSettingsCommand::SetThemeMode("pureWhite".into()),
                    )),
                )
            })?;
            frame(h, cx).await?;
            align(h, "home-calendar-panel", cx).await?;
            click(h, "home-month-prev", cx)?;
            frame(h, cx).await?;
            move_to(h, None, cx)?;
            let october = capture(h, &out, "october", cx).await?;
            anyhow::ensure!(
                october["elements"]["home-calendar-2026-10"].is_array(),
                "October not shown"
            );
            records.push(october);
            click(h, "home-month-next", cx)?;
            frame(h, cx).await?;
            let november = capture(h, &out, "november-returned", cx).await?;
            anyhow::ensure!(
                november["elements"]["home-calendar-2026-11"].is_array()
                    && november["elements"]["home-calendar-2026-10"].is_null(),
                "Next month did not return to November: {november}"
            );
            records.push(november);
            click(h, "home-month-next", cx)?;
            let disabled = capture(h, &out, "november-next-disabled", cx).await?;
            anyhow::ensure!(
                disabled["elements"]["home-calendar-2026-11"].is_array()
                    && disabled["elements"]["home-calendar-2026-12"].is_null(),
                "Disabled next month advanced: {disabled}"
            );
            records.push(disabled);
            for width in [860, 700, 500] {
                resize(h, width, 900, cx).await?;
                for (suffix, id) in [
                    ("rank", "home-footprint-grid"),
                    ("calendar", "home-calendar-panel"),
                    ("albums", "home-gallery-grid"),
                ] {
                    align(h, id, cx).await?;
                    move_to(h, None, cx)?;
                    records.push(capture(h, &out, &format!("width-{width}-{suffix}"), cx).await?);
                }
            }
            resize(h, 1264, 900, cx).await?;
            align(h, "home-gallery-grid", cx).await?;
            for (id, name, key, value) in [
                (
                    "home-gallery-1",
                    "album-press",
                    "home-gallery-1-cover",
                    "shrink",
                ),
                (
                    "home-gallery-all",
                    "more-press",
                    "home-gallery-all",
                    "scale",
                ),
            ] {
                move_to(h, Some(id), cx)?;
                frame(h, cx).await?;
                if name == "more-press" {
                    let hovered = capture(h, &out, "more-hover", cx).await?;
                    let v: serde_json::Value =
                        serde_json::from_str(hovered["values"][key].as_str().unwrap())?;
                    anyhow::ensure!(v["shift"] == 2., "more hover {v}");
                    records.push(hovered);
                }
                cx.update_window(h.into(), |_, w, cx| {
                    w.dispatch_event(
                        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                            button: gpui::MouseButton::Left,
                            position: w.mouse_position(),
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                })?;
                let pressed = capture(h, &out, name, cx).await?;
                let v: serde_json::Value =
                    serde_json::from_str(pressed["values"][key].as_str().unwrap())?;
                anyhow::ensure!(
                    (v[value].as_f64().unwrap() - if name == "album-press" { 0.98 } else { 0.97 })
                        .abs()
                        < 0.0001,
                    "press state {v}"
                );
                records.push(pressed);
                move_to(h, None, cx)?;
                cx.update_window(h.into(), |_, w, cx| {
                    w.dispatch_event(
                        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                            button: gpui::MouseButton::Left,
                            position: w.mouse_position(),
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                })?;
                let released = capture(
                    h,
                    &out,
                    if name == "album-press" {
                        "album-release-outside"
                    } else {
                        "more-release-outside"
                    },
                    cx,
                )
                .await?;
                let v: serde_json::Value =
                    serde_json::from_str(released["values"][key].as_str().unwrap())?;
                anyhow::ensure!(v[value] == 1., "release state {v}");
                records.push(released);
            }
            align(h, "home-footprint-grid", cx).await?;
            click(h, "home-rank-1", cx)?;
            let ids = (1..=12).map(|i| format!("a{i}")).collect::<Vec<_>>();
            let mut q = serde_json::Value::Null;
            for _ in 0..30 {
                frame(h, cx).await?;
                q = queue(&rt)?;
                if q["index"] == 2 {
                    break;
                }
            }
            anyhow::ensure!(q["ids"] == json!(ids) && q["index"] == 2, "rank query {q}");
            records.push(json!({"name":"rank-playback","queue":q}));
            align(h, "home-gallery-grid", cx).await?;
            click(h, "home-gallery-0", cx)?;
            for _ in 0..30 {
                frame(h, cx).await?;
                q = queue(&rt)?;
                if q["ids"].as_array().is_some_and(|a| a.len() == 5) {
                    break;
                }
            }
            anyhow::ensure!(
                q["ids"] == json!(["a1", "a2", "a5", "a8", "a11"]),
                "album query {q}"
            );
            records.push(json!({"name":"album-playback","queue":q}));
            move_to(h, None, cx)?;
            for _ in 0..90 {
                super::super::lyrics_settings_probe::key(h, "tab", cx)?;
                cx.update_window(h.into(), |_, w, cx| {
                    w.refresh();
                    w.draw(cx).clear(cx);
                })?;
                let focused = cx.update(|cx| {
                    cx.global::<twilight_ui::audit::NativeUiAudit>()
                        .values
                        .get("home-gallery-1-cover")
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                        .is_some_and(|v| v["focused"] == true)
                });
                if focused {
                    break;
                }
            }
            let focused = capture(h, &out, "album-keyboard-focus", cx).await?;
            let value: serde_json::Value = serde_json::from_str(
                focused["values"]["home-gallery-1-cover"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("album keyboard audit missing"))?,
            )?;
            anyhow::ensure!(
                value["focused"] == true && value["reveal"] == 1.,
                "album keyboard focus {value}"
            );
            records.push(focused);
            super::super::lyrics_settings_probe::key(h, "enter", cx)?;
            for _ in 0..30 {
                frame(h, cx).await?;
                q = queue(&rt)?;
                if q["ids"].as_array().is_some_and(|a| a.len() == 4) {
                    break;
                }
            }
            anyhow::ensure!(
                q["ids"] == json!(["a4", "a7", "a9", "a12"]),
                "album keyboard query {q}"
            );
            records.push(json!({"name":"album-keyboard-playback","queue":q}));
            h.update(cx, |app, _, _| {
                push_event(
                    &app.event_queue,
                    AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                        AppearanceSettingsCommand::SetMotionPreference("reduced".into()),
                    )),
                )
            })?;
            frame(h, cx).await?;
            move_to(h, Some("home-gallery-1"), cx)?;
            let reduced = capture(h, &out, "album-reduced-hover", cx).await?;
            let value: serde_json::Value =
                serde_json::from_str(reduced["values"]["home-gallery-1-cover"].as_str().unwrap())?;
            anyhow::ensure!(
                value["lift"] == 0. && value["reveal"] == 1.,
                "album reduced motion {value}"
            );
            records.push(reduced);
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
            let _ = shot(h, &out, "failure-home-lower", cx);
        }
        *done.lock().unwrap() = Some(result);
        cx.update(|cx| cx.quit());
    })
    .detach();
}
