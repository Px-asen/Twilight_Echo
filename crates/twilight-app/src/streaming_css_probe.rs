//! Hidden production renderer acceptance for shared streaming components.
//! Imported under appearance_studio_probe; the coordinator owns process lifetime.
use super::library_css_probe::{event, frames, resize};
#[path="streaming_css_motion_probe.rs"] mod motion;
#[path="streaming_keyframes_probe.rs"] mod keyframes;
use super::*;
use anyhow::Context as _;
use appearance_controller::Event;
use serde_json::Value;
use twilight_theme::{ThemeTone, WorkshopProject, WorkshopSurface};
use twilight_ui::workspaces::appearance_workspace::{
    AppearancePartId, AppearanceWorkspaceTab, WorkshopPreviewState,
};

fn marks(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    Ok(h.update(cx, |_, w, cx| {
        let prefix = format!("window:{:?}:", w.window_handle().window_id());
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let marks = audit
            .elements
            .iter()
            .filter_map(|(k, v)| {
                k.strip_prefix(&prefix)
                    .filter(|k| k.starts_with("stream") || k.starts_with("disc"))
                    .map(|k| (k, v))
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        json!(marks)
    })?)
}
fn snap(
    h: H,
    out: &Path,
    name: &str,
    source: &Value,
    preview: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    shot(h, out, name, cx)?;
    let native=h.update(cx,|app,w,cx|{
        let prefix=format!("window:{:?}:",w.window_handle().window_id());
        let styles=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let styles=styles.iter().filter_map(|(key,s)|{
            let key=if preview{if key.starts_with("window:"){return None}key.as_str()}else{key.strip_prefix(&prefix)?};
            ["streaming-","music-","detail-stage","stage-","row-","col-","track-","eq-bars","part-"]
                .iter().any(|p|key.starts_with(p)).then(||(key.to_owned(),json!({"properties":s.properties,"font":s.font_px,"variables":s.variables})))
        }).collect::<std::collections::BTreeMap<_,_>>();
        let controls = cx.global::<twilight_ui::audit::NativeUiAudit>().values.iter()
            .filter_map(|(key, value)| key.strip_prefix(&prefix)
                .and_then(|key| key.strip_prefix("streaming-state-"))
                .and_then(|key| serde_json::from_str::<Value>(value).ok().map(|value| (key, value))))
            .collect::<std::collections::BTreeMap<_,_>>();
        let q=app.runtime.as_ref().and_then(|r|r.app().playback().snapshot().window);
        json!({"hidden":true,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"styles":styles,"controls":controls,"discovery":app.discovery_pages.read(cx).observed(),"detail":app.discovery_pages.read(cx).observed_detail(cx),"library":app.provider_library.read(cx).observed(),"queue":q.map(|q|json!({"total":q.queue.total,"index":q.queue.index,"current":q.current.map(|t|t.track_id)})),"dialog":app.dialogs_host.read(cx).model.active_dialog})
    })?;
    let value = json!({"name":name,"source":source,"native":native,"marks":marks(h,cx)?});
    fs::write(
        out.join(format!("{name}-receipt.json")),
        serde_json::to_vec_pretty(&value)?,
    )?;
    Ok(value)
}
fn source_cases<'a>(input: &'a Value) -> impl Fn(&str) -> &'a Value + 'a {
    move |name| input["liveCases"].get(name).unwrap_or(&Value::Null)
}
async fn preview_ready(
    h: H,
    surface: WorkshopSurface,
    state: WorkshopPreviewState,
    width: u16,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    for _ in 0..70 {
        frame(h, cx).await?;
        if h.update(cx, |_, _, cx| {
            let a = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
            a.get("appearance-native-viewport")
                .and_then(|v| v.first())
                .is_some_and(|v| v[0] == width as f32 && v[1] == 760.)
                && a.get(&format!(
                    "appearance-workshop-captured-{}-{}",
                    surface.as_str(),
                    state.as_str()
                ))
                .and_then(|v| v.first())
                .is_some_and(|v| v[2] == v[3])
        })? {
            return Ok(());
        }
    }
    anyhow::bail!(
        "streaming preview failed to capture {} {}",
        surface.as_str(),
        state.as_str()
    )
}
async fn route(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.set_active_tool(None, cx);
        app.navigate_page_root("streaming-home", false, cx);
        if app.shell.read(cx).model.menu_open {
            push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu));
        }
    })?;
    frames(h, cx).await
}
async fn ready(h: H, field: &str, value: Value, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..50 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| {
            let page = app.discovery_pages.read(cx);
            let state = if field == "sections" {
                page.observed()
            } else {
                page.observed_detail(cx)
            };
            state["busy"] != true && state[field] == value
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("streaming state did not settle: {field}={value}")
}
async fn scroll(h: H, dy: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    scroll_at(h, dy, 380., cx).await
}
async fn scroll_at(h: H, dy: f32, y: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(w.viewport_size().width * 0.55, px(y)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(dy))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
fn fresh_marks(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let prefix = format!("window:{:?}:", w.window_handle().window_id());
        let audit = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        audit.elements.retain(|key, _| {
            let local = key.strip_prefix(&prefix).unwrap_or(key);
            !local.starts_with("stream") && !local.starts_with("disc")
        });
        audit.values.retain(|key, _| !key.strip_prefix(&prefix)
            .is_some_and(|local| local.starts_with("streaming-state-")));
        w.refresh();
        w.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })?
}
async fn show(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<[f32; 4]> {
    let header = id.starts_with("stream-batch-") || id.starts_with("stream-detail-")
        || id == "stream-selection-clear";
    let pager = id.starts_with("stream-part-") && !id.starts_with("stream-part-group-");
    let mut revealed_header = false;
    let mut revealed_pager = false;
    let mut last = None;
    for _ in 0..12 {
        fresh_marks(h, cx)?;
        let (bounds, viewport, top) = h.update(cx, |_, w, cx| {
            let audit = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
            let bounds = audit
                .get(&format!("window:{:?}:{id}", w.window_handle().window_id()))
                .or_else(|| audit.get(id))
                .and_then(|v| v.first())
                .copied();
            let top = audit.get("stream-sticky-heading").and_then(|v| v.first())
                .map_or(50., |b| b[1] + b[3] + 1.);
            (bounds, [w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()], top)
        })?;
        last = bounds;
        if let Some(b) = bounds {
            let bottom_clearance = if id == "stream-detail-locate-playing" { 66. } else { 108. };
            if b[2] > 0. && b[3] > 0. && b[0] >= 0. && b[0] + b[2] <= viewport[0]
                && b[1] >= top && b[1] + b[3] <= viewport[1] - bottom_clearance {
                return Ok(b);
            }
            scroll(h, (160. - b[1]).clamp(-1600., 1600.), cx).await?;
        } else if header && !revealed_header {
            // Virtual item zero owns the selection/actions header. Wheel it
            // back into the real rendered list before looking up its controls.
            scroll(h, 100000., cx).await?;
            revealed_header = true;
        } else if pager && !revealed_pager {
            scroll(h, -100000., cx).await?;
            revealed_pager = true;
        } else {
            frame(h, cx).await?;
        }
    }
    anyhow::bail!("streaming target not visible: {id}; last bounds {last:?}")
}
async fn pointer(
    h: H,
    id: &str,
    phase: &str,
    control: bool,
    shift: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let b = show(h, id, cx).await?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let p = gpui::point(
            px(b[0]
                + if id.starts_with("stream-row-") && !id.contains("play") && !id.contains("title")
                {
                    3.
                } else {
                    b[2] * 0.5
                }),
            px(b[1] + b[3] * 0.5),
        );
        let modifiers = gpui::Modifiers {
            control,
            shift,
            ..Default::default()
        };
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                modifiers,
                ..Default::default()
            }),
            cx,
        );
        if matches!(phase, "click" | "down") {
            w.dispatch_event(
                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                    position: p,
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    modifiers,
                    ..Default::default()
                }),
                cx,
            );
        }
        if matches!(phase, "click" | "up") {
            w.dispatch_event(
                gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                    position: p,
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    modifiers,
                    ..Default::default()
                }),
                cx,
            );
        }
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
fn type_text(h: H, text: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        for ch in text.chars() {
            w.dispatch_keystroke(
                gpui::Keystroke {
                    key: if ch == ' ' {
                        "space".into()
                    } else {
                        ch.to_ascii_lowercase().to_string()
                    },
                    key_char: Some(ch.to_string()),
                    modifiers: Default::default(),
                },
                cx,
            );
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn queue(
    h: H,
    rt: &TwilightRuntime,
    total: usize,
    index: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    for _ in 0..45 {
        frame(h, cx).await?;
        if let Some(q) = rt.app().playback().snapshot().window
            && q.queue.total == total
            && q.queue.index == index as i64
        {
            rt.app().playback().pause()?;
            let mut ids = vec![];
            for offset in (0..total).step_by(200) {
                ids.extend(
                    twilight_core::twilight_db::queue::read_queue_page(
                        rt.app().db(),
                        &q.queue.id,
                        offset,
                        200,
                    )?
                    .items
                    .into_iter()
                    .map(|t| t.track_id),
                );
            }
            return Ok(json!({"total":total,"index":index,"ids":ids,"audioBackend":"bridge-pcm"}));
        }
    }
    anyhow::bail!("streaming queue did not become {total}@{index}")
}
async fn mode(rt: &Arc<TwilightRuntime>, value: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let rt = rt.clone();
    let value = value.to_owned();
    let task = cx.update(|cx| {
        gpui_tokio::Tokio::spawn(cx, async move {
            rt.plugin_manager()
                .invoke_provider(
                    "com.example.meridian",
                    "meridian",
                    "fetchPlaylistCategories",
                    &[json!({"fixtureMode":value})],
                    None,
                )
                .await
        })
    });
    Ok(task.await??)
}
async fn wait_for_fixture_circuit(rt: &Arc<TwilightRuntime>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let start = std::time::Instant::now();
    loop {
        let rt = rt.clone();
        let diagnostics = cx.update(|cx| {
            gpui_tokio::Tokio::spawn(cx, async move {
                rt.plugin_manager().worker_diagnostics(Some("com.example.meridian")).await
            })
        }).await?;
        let worker = diagnostics.first().ok_or_else(|| anyhow::anyhow!("fixture diagnostics missing"))?;
        anyhow::ensure!(!worker.crash_loop_tripped, "fixture entered a plugin crash loop");
        if !worker.circuit_open {
            return Ok(());
        }
        anyhow::ensure!(start.elapsed() < std::time::Duration::from_secs(90), "fixture circuit did not reopen");
        // The fixture control shares the production RPC circuit. Deliberate
        // section failures may open it; let the real cooldown expire before
        // restoring the service and using the visible retry button.
        cx.background_executor().timer(std::time::Duration::from_millis(
            (worker.circuit_remaining_ms + 20).clamp(50, 3_000),
        )).await;
    }
}
async fn restart_home(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.navigate_page_root("local-home", false, cx)
    })?;
    frames(h, cx).await?;
    route(h, cx).await
}
async fn focus_control(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    show(h, id, cx).await?;
    cx.update_window(h.into(), |_, w, cx| w.blur(cx))?;
    for _ in 0..100 {
        super::super::lyrics_settings_probe::key(h, "tab", cx)?;
        cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        if h.update(cx, |_, w, cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .values
                .get(&format!(
                    "window:{:?}:streaming-state-{id}",
                    w.window_handle().window_id()
                ))
                .and_then(|v| serde_json::from_str::<Value>(v).ok())
                .is_some_and(|s| s["focusVisible"] == true)
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("native Tab did not focus {id}")
}
fn has_control_focus(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<bool> {
    h.update(cx, |_, w, cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .values
            .get(&format!("window:{:?}:streaming-state-{id}", w.window_handle().window_id()))
            .and_then(|v| serde_json::from_str::<Value>(v).ok())
            .is_some_and(|s| s["focus"] == true)
    }).map_err(Into::into)
}
async fn tone(h: H, dark: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    // This is a production page, not the Workshop canvas. Dispatch through the
    // ordinary event queue and check its effective tone; the Studio `event`
    // helper requires a preview viewport that has deliberately been closed.
    h.update(cx, |app, _, _| {
        push_event(&app.event_queue, AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
            twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::SetThemeMode(
                if dark { "dark" } else { "pureWhite" }.into(),
            ),
        )));
    })?;
    frames(h, cx).await?;
    let expected = if dark { ThemeTone::Dark } else { ThemeTone::PureWhite };
    anyhow::ensure!(h.update(cx, |_, window, cx| {
        ActiveThemeState::for_window(window, cx).is_some_and(|theme| theme.tone == expected)
    })?, "production streaming tone did not become {expected:?}");
    Ok(())
}
async fn part_rows(h: H, count: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..70 {
        frame(h, cx).await?;
        if h.update(cx, |a, _, cx| {
            let state = a.discovery_pages.read(cx).observed_detail(cx);
            state["parts"]["rows"] == count && state["parts"]["pending"] == 0
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("part projection did not settle to {count} rows")
}
// SetWindowPos normally sends WM_WINDOWPOSCHANGING, which caps the hidden
// top-level window to the monitor's maximum tracking size. This one source
// specimen is taller than the monitor and must show the entire 20-row page.
async fn resize_parts_specimen(h: H, raw: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    use windows::Win32::{Foundation::{HWND, RECT}, UI::{
        HiDpi::{GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext},
        WindowsAndMessaging::{GetClientRect, GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSENDCHANGING, SWP_NOZORDER},
    }};
    let desired = [1180, 2100];
    let requested = h.update(cx, |_, w, _| {
        let scale = w.scale_factor();
        [(desired[0] as f32 * scale).round() as i32, (desired[1] as f32 * scale).round() as i32]
    })?;
    cx.background_executor().spawn(async move {
        let hwnd = HWND(raw as *mut _);
        let mut client = RECT::default();
        let mut outer = RECT::default();
        unsafe {
            let previous = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd));
            let result = (|| -> anyhow::Result<()> {
                GetClientRect(hwnd, &mut client)?;
                GetWindowRect(hwnd, &mut outer)?;
                SetWindowPos(hwnd, None, 0, 0,
                    requested[0] + outer.right - outer.left - (client.right - client.left),
                    requested[1] + outer.bottom - outer.top - (client.bottom - client.top),
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOSENDCHANGING)?;
                Ok(())
            })();
            SetThreadDpiAwarenessContext(previous);
            result
        }
    }).await?;
    frames(h, cx).await?;
    let actual = h.update(cx, |_, w, _| {
        [w.viewport_size().width.as_f32().round() as i32,
         w.viewport_size().height.as_f32().round() as i32]
    })?;
    anyhow::ensure!(actual == desired, "first-page capture needs {desired:?}, got {actual:?}");
    Ok(())
}
async fn run_parts(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    input: &Value,
    hwnd: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let mut records = vec![];
    let source = |name: &str| {
        input["cases"]
            .as_array()
            .and_then(|cases| cases.iter().find(|r| r["name"] == name))
            .map(|r| r["computed"].clone())
            .unwrap_or(Value::Null)
    };
    let group = "stream-part-group-bili:BV1TEPart000";
    let next = "stream-part-next-bili:BV1TEPart000";
    let select = "stream-part-page-bili:BV1TEPart000";
    let collapse = "stream-part-collapse-bili:BV1TEPart000";
    let locator = "stream-detail-locate-playing";
    route(h, cx).await?;
    tone(h, false, cx).await?;
    resize(h, hwnd, 1180, cx).await?;
    ready(h, "sections", json!(3), cx).await?;
    pointer(h, "disc-card-全部-hot-0", "click", false, false, cx).await?;
    part_rows(h, 1, cx).await?;
    scroll(h, 100000., cx).await?;
    records.push(snap(
        h,
        out,
        "live-parts-collapsed",
        &source("live-parts-collapsed"),
        false,
        cx,
    )?);
    pointer(h, group, "click", false, false, cx).await?;
    part_rows(h, 22, cx).await?;
    scroll(h, 100000., cx).await?;
    records.push(snap(
        h,
        out,
        "live-parts-expanded-top",
        &source("live-parts-expanded-top"),
        false,
        cx,
    )?);
    resize_parts_specimen(h, hwnd, cx).await?;
    scroll(h, 100000., cx).await?;
    show(h, select, cx).await?;
    anyhow::ensure!(
        h.update(cx, |a, _, cx| {
            a.discovery_pages.read(cx).observed_detail(cx)["scroll"]["offset"]
                .as_f64()
                .is_some_and(|offset| offset.abs() < 0.01)
        })?,
        "the full first-page capture moved away from the source scroll origin"
    );
    records.push(snap(
        h,
        out,
        "live-parts-first-pager",
        &source("live-parts-first-pager"),
        false,
        cx,
    )?);
    resize(h, hwnd, 1180, cx).await?;
    scroll(h, -100000., cx).await?;
    show(h, select, cx).await?;
    records.push(snap(h, out, "live-parts-first-pager-scrolled", &Value::Null, false, cx)?);
    focus_control(h, select, cx).await?;
    super::super::lyrics_settings_probe::key(h, "end", cx)?;
    part_rows(h, 4, cx).await?;
    fresh_marks(h, cx)?;
    anyhow::ensure!(has_control_focus(h, group, cx)?, "paging did not restore focus to the part disclosure");
    scroll(h, 100000., cx).await?;
    records.push(snap(
        h,
        out,
        "live-parts-last-page",
        &source("live-parts-last-page"),
        false,
        cx,
    )?);
    pointer(h, "stream-row-play-20", "click", false, false, cx).await?;
    let queued = queue(h, rt, 22, 20, cx).await?;
    let expected_ids = (1001..=1022).map(|id| format!("bili:BV1TEPart000:{id}")).collect::<Vec<_>>();
    anyhow::ensure!(queued["ids"] == json!(expected_ids), "part queue did not retain every chapter identity in order");
    scroll(h, 100000., cx).await?;
    records.push(snap(
        h,
        out,
        "live-parts-playing-21",
        &source("live-parts-playing-21"),
        false,
        cx,
    )?);
    tone(h, true, cx).await?;
    records.push(snap(
        h,
        out,
        "live-parts-dark",
        &source("live-parts-dark"),
        false,
        cx,
    )?);
    for width in [760, 640] {
        resize(h, hwnd, width, cx).await?;
        scroll(h, 100000., cx).await?;
        let name = format!("live-parts-{width}");
        records.push(snap(h, out, &name, &source(&name), false, cx)?);
    }
    let before = h.update(cx, |a, _, cx| a.discovery_pages.read(cx).observed_detail(cx))?;
    let transport = rt.app().playback().snapshot();
    let queue_before = transport.window.as_ref()
        .ok_or_else(|| anyhow::anyhow!("part queue vanished before locate"))?;
    pointer(h, locator, "click", false, false, cx).await?;
    fresh_marks(h, cx)?;
    let after = h.update(cx, |a, _, cx| a.discovery_pages.read(cx).observed_detail(cx))?;
    let after_marks = marks(h, cx)?;
    // A playing row renders an equalizer instead of its Play action.
    let row = after_marks["stream-row-20"][0].as_array()
        .ok_or_else(|| anyhow::anyhow!("locator did not bring P21 into the rendered list"))?;
    let y = row[1].as_f64().unwrap_or_default();
    anyhow::ensure!(y > 70. && y < 585., "locator did not bring P21 above the player: {row:?}");
    anyhow::ensure!(after_marks[locator].is_null(), "locator remained visible after P21 was revealed");
    anyhow::ensure!(before["scroll"]["offset"] != after["scroll"]["offset"]
        && before["query"] == after["query"]
        && before["parts"]["preferences"] == after["parts"]["preferences"],
        "locator must only move the viewport");
    let located_transport = rt.app().playback().snapshot();
    let queue_after = located_transport.window.as_ref()
        .ok_or_else(|| anyhow::anyhow!("part queue vanished after locate"))?;
    anyhow::ensure!(queue_before.queue.id == queue_after.queue.id
        && queue_before.queue.index == queue_after.queue.index
        && queue_before.current.as_ref().map(|x| &x.entry_id) == queue_after.current.as_ref().map(|x| &x.entry_id)
        && transport.clock.state == located_transport.clock.state,
        "locator changed the playing occurrence or transport");
    records.push(snap(h, out, "live-parts-located-21", &Value::Null, false, cx)?);
    resize(h, hwnd, 1180, cx).await?;
    tone(h, false, cx).await?;
    scroll(h, -100000., cx).await?;
    pointer(h, collapse, "click", false, false, cx).await?;
    part_rows(h, 1, cx).await?;
    scroll(h, 100000., cx).await?;
    fresh_marks(h, cx)?;
    anyhow::ensure!(marks(h, cx)?[locator].is_null(), "collapsed group offered to locate a hidden part");
    records.push(snap(
        h,
        out,
        "live-parts-collapsed-playing",
        &source("live-parts-collapsed-playing"),
        false,
        cx,
    )?);
    pointer(h, "stream-detail-query", "click", false, false, cx).await?;
    type_text(h, "分P 21", cx)?;
    part_rows(h, 3, cx).await?;
    scroll(h, 100000., cx).await?;
    records.push(snap(
        h,
        out,
        "live-parts-filtered",
        &source("live-parts-filtered"),
        false,
        cx,
    )?);
    pointer(h, "stream-detail-clear", "click", false, false, cx).await?;
    part_rows(h, 1, cx).await?;
    pointer(h, "stream-detail-query", "click", false, false, cx).await?;
    type_text(h, "分P 01", cx)?;
    part_rows(h, 3, cx).await?;
    fresh_marks(h, cx)?;
    anyhow::ensure!(marks(h, cx)?[locator].is_null(), "filter offered to locate an excluded part");
    pointer(h, "stream-detail-clear", "click", false, false, cx).await?;
    part_rows(h, 1, cx).await?;
    pointer(h, group, "click", false, false, cx).await?;
    part_rows(h, 22, cx).await?;
    scroll(h, -100000., cx).await?;
    fresh_marks(h, cx)?;
    anyhow::ensure!(marks(h, cx)?[locator].is_null(), "page one offered to locate a part on page two");
    pointer(h, next, "click", false, false, cx).await?;
    part_rows(h, 4, cx).await?;
    pointer(h, select, "click", false, false, cx).await?;
    pointer(h, &format!("{select}-0"), "click", false, false, cx).await?;
    part_rows(h, 22, cx).await?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"completed":true,"parts":true,"records":records,"queue":queued,"keyboardSelectEnd":true,"pointerPageSelect":true,"pointerNext":true,"locator":{"width":640,"rowY":y,"before":before["scroll"],"after":after["scroll"],"collapsedHidden":true,"otherPageHidden":true,"excludedHidden":true,"queueUnchanged":true},"hidden":true,"input":"process-local native pointer and keyboard"}),
        )?,
    )?;
    Ok(())
}
async fn run_switcher(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    input: &Value,
    hwnd: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let multiple = input["switcher"] == "switcher-multiple";
    let source = source_cases(input);
    let compare = |name: &str, selector: &str, bounds: [f32; 4]| -> anyhow::Result<()> {
        let state = source(name);
        if !state.is_null() {
            let expected = &state["nodes"][selector][0]["rect"];
            anyhow::ensure!(bounds.iter().enumerate().all(|(i, value)| {
                expected[i].as_f64().is_some_and(|source| (source - *value as f64).abs() <= 2.)
            }), "{name}: {selector} Electron {expected}, GPUI {bounds:?}");
        }
        Ok(())
    };
    route(h, cx).await?;
    ready(h, "sections", json!(3), cx).await?;
    let mut records = vec![];
    let mut geometry = vec![];
    for width in [1180, 900, 760, 640, 560] {
        resize(h, hwnd, width, cx).await?;
        let copy = show(h, "disc-mast-copy", cx).await?;
        let trigger = show(h, "disc-provider", cx).await?;
        anyhow::ensure!((trigger[3] - 38.).abs() <= 1., "source pill height: {trigger:?}");
        if width <= 900 {
            anyhow::ensure!(
                (trigger[0] - copy[0]).abs() <= 1. && trigger[1] >= copy[1] + copy[3] + 11.,
                "source pill did not stack at {width}: copy={copy:?}, trigger={trigger:?}"
            );
        } else {
            anyhow::ensure!(
                trigger[0] > copy[0] + copy[2] && trigger[1] < copy[1] + copy[3],
                "source pill did not align with the desktop header: {copy:?}, {trigger:?}"
            );
        }
        geometry.push(json!({"width":width,"copy":copy,"trigger":trigger}));
        let name = format!("switcher-closed-{width}");
        records.push(snap(h, out, &name, source(&name), false, cx)?);
        compare(&name, ".provider-switcher-trigger", trigger)?;
    }
    resize(h, hwnd, 640, cx).await?;
    let before = rt.app().playback().snapshot();
    let before_favorite = rt.observe_favorite(before.window.as_ref().and_then(|w| w.current.as_ref()));
    let hero = show(h, "disc-hero-play", cx).await?;
    pointer(h, "disc-provider", "click", false, false, cx).await?;
    fresh_marks(h, cx)?;
    if multiple {
        let menu = show(h, "disc-provider-menu", cx).await?;
        let trigger = show(h, "disc-provider", cx).await?;
        anyhow::ensure!(
            (menu[2] - 220.).abs() <= 1. && (menu[1] - (trigger[1] + trigger[3] + 8.)).abs() <= 2.
                && menu[0] >= 7. && show(h, "disc-hero-play", cx).await? == hero,
            "source list is not an anchored overlay: {menu:?}"
        );
        let open = "switcher-open-640";
        records.push(snap(h, out, open, source(open), false, cx)?);
        compare(open, ".provider-switcher-trigger", trigger)?;
        compare(open, ".provider-switcher-menu", menu)?;
        let key = super::super::lyrics_settings_probe::key;
        key(h, "escape", cx)?;
        fresh_marks(h, cx)?;
        anyhow::ensure!(marks(h, cx)?["disc-provider-menu"].is_null(), "Escape left the provider list open");
        anyhow::ensure!(has_control_focus(h, "disc-provider", cx)?, "Escape lost focus from the source switcher");
        key(h, "enter", cx)?;
        show(h, "disc-source-meridian-alt", cx).await?;
        pointer(h, "disc-mast-copy", "click", false, false, cx).await?;
        fresh_marks(h, cx)?;
        anyhow::ensure!(marks(h, cx)?["disc-provider-menu"].is_null(), "outside click left the provider list open");
        pointer(h, "disc-provider", "click", false, false, cx).await?;
        pointer(h, "disc-source-meridian", "click", false, false, cx).await?;
        anyhow::ensure!(h.update(cx, |a, _, cx| {
            let p = a.discovery_pages.read(cx).observed();
            p["provider"] == "meridian" && p["busy"] == false
        })?, "choosing the active provider reloaded the catalog");
        pointer(h, "disc-provider", "click", false, false, cx).await?;
        pointer(h, "disc-source-meridian-alt", "click", false, false, cx).await?;
        ready(h, "sections", json!(3), cx).await?;
        anyhow::ensure!(rt.app().settings().snapshot().streaming_active_provider == "meridian-alt"
            && h.update(cx, |a, _, cx| a.discovery_pages.read(cx).observed()["hero"] == "港湾日选")?,
            "new source did not persist and render its feed");
        let selected = "switcher-selected-640";
        records.push(snap(h, out, selected, source(selected), false, cx)?);
        compare(selected, ".provider-switcher-trigger", show(h, "disc-provider", cx).await?)?;
        pointer(h, "disc-provider", "click", false, false, cx).await?;
        key(h, "tab", cx)?;
        fresh_marks(h, cx)?;
        anyhow::ensure!(has_control_focus(h, "disc-source-meridian", cx)?, "Tab did not reach the source option");
        key(h, "shift-tab", cx)?;
        fresh_marks(h, cx)?;
        anyhow::ensure!(has_control_focus(h, "disc-provider", cx)? && marks(h, cx)?["disc-provider-menu"].is_array(),
            "Shift+Tab from the first option lost the open trigger");
        for id in ["disc-source-meridian", "disc-source-meridian-alt"] {
            key(h, "tab", cx)?;
            fresh_marks(h, cx)?;
            anyhow::ensure!(has_control_focus(h, id, cx)?, "source focus order skipped {id}");
        }
        key(h, "tab", cx)?;
        fresh_marks(h, cx)?;
        anyhow::ensure!(marks(h, cx)?["disc-provider-menu"].is_null() && !has_control_focus(h, "disc-provider", cx)?,
            "Tab out of the last option did not leave the switcher");
        pointer(h, "disc-provider", "click", false, false, cx).await?;
        key(h, "tab", cx)?;
        fresh_marks(h, cx)?;
        anyhow::ensure!(has_control_focus(h, "disc-source-meridian", cx)?, "Tab did not return to the first option");
        key(h, "enter", cx)?;
        ready(h, "sections", json!(3), cx).await?;
        anyhow::ensure!(rt.app().settings().snapshot().streaming_active_provider == "meridian",
            "Enter on a focused option did not restore the first provider");
    } else {
        anyhow::ensure!(marks(h, cx)?["disc-provider-menu"].is_null()
            && show(h, "disc-hero-play", cx).await? == hero,
            "clicking the only provider opened a menu or moved the content");
        anyhow::ensure!(!has_control_focus(h, "disc-provider", cx)?, "single provider pill took focus");
    }
    let after = rt.app().playback().snapshot();
    let after_favorite = rt.observe_favorite(after.window.as_ref().and_then(|w| w.current.as_ref()));
    let queue = |value: &twilight_core::playback::PlaybackCoordinatorState| {
        value.window.as_ref().map(|w| (w.queue.id.clone(), w.queue.revision, w.queue.index))
    };
    anyhow::ensure!(before.clock.track_id == after.clock.track_id && before.clock.state == after.clock.state
            && before.clock.position == after.clock.position && before.play_mode == after.play_mode
            && before_favorite == after_favorite && queue(&before) == queue(&after),
        "source header changed playback");
    fs::write(out.join("receipt.json"), serde_json::to_vec_pretty(&json!({
        "completed":true, "hidden":true, "multiple":multiple,
        "records":records,"geometry":geometry,"transportUnchanged":true,
        "transport":{"track":before.clock.track_id,"state":before.clock.state,"mode":before.play_mode,
            "position":before.clock.position,"favorite":before_favorite,"queue":queue(&before)},
    }))?)?;
    Ok(())
}

async fn run_visual(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    input: &Value,
    hwnd: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let source = source_cases(input);
    route(h, cx).await?;
    ready(h, "sections", json!(3), cx).await?;
    let transport = || -> anyhow::Result<Value> {
        let state = rt.app().playback().snapshot();
        let window = state.window.context("visual fixture did not load a queue")?;
        let track = window.current.as_ref().context("visual fixture has no current occurrence")?;
        let favorite = rt.observe_favorite(Some(track));
        Ok(json!({
            "track":track.track_id, "state":state.clock.state, "position":state.clock.position,
            "mode":state.play_mode, "favorite":favorite,
            "queue":{"id":window.queue.id,"index":window.queue.index,"revision":window.queue.revision}
        }))
    };
    let before = transport()?;
    anyhow::ensure!(before["track"] == "a1" && before["state"] == "paused"
        && before["position"].as_f64() == Some(0.) && before["mode"] == "listLoop"
        && before["favorite"]["available"] == true && before["favorite"]["liked"] == false
        && before["favorite"]["loading"] == false, "unexpected visual transport: {before}");
    let mut records = Vec::new();
    for detail in [false, true] {
        if detail {
            resize(h, hwnd, 1180, cx).await?;
            pointer(h, "disc-hero-open", "click", false, false, cx).await?;
            ready(h, "filtered", json!(225), cx).await?;
        }
        let surface = if detail { "detail" } else { "home" };
        for (width, dark) in [(1180, false), (920, false), (760, false), (640, false), (560, false), (1180, true)] {
            resize(h, hwnd, width, cx).await?;
            if dark {
                tone(h, true, cx).await?;
            }
            cx.update_window(h.into(), |_, w, cx| {
                w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position: gpui::point(px(12.), px(42.)),
                    ..Default::default()
                }), cx);
            })?;
            frames(h, cx).await?;
            fresh_marks(h, cx)?;
            let suffix = if dark { "-dark" } else { "" };
            let name = format!("visual-{surface}-{width}{suffix}");
            let reference = source(&name);
            anyhow::ensure!(reference["viewport"] == json!([width, 727])
                && reference["referenceRunCompleted"] == true, "missing complete Electron reference: {name}");
            let record = snap(h, out, &name, reference, false, cx)?;
            let native = &record["native"];
            anyhow::ensure!([width, 727].iter().enumerate().all(|(axis, value)|
                native["viewport"][axis].as_f64() == Some(f64::from(*value))) && native["dialog"].is_null()
                && native["discovery"]["error"] == ""
                && h.update(cx, |app, _, _| app.notice_store.active.is_empty())?,
                "{name}: unexpected viewport or overlay");
            if detail {
                let state = &native["detail"];
                anyhow::ensure!(state["selectedCount"] == 0 && state["filtered"] == 225
                    && state["query"] == "" && state["error"] == "" && state["actions"]["notice"].is_null()
                    && state["scroll"]["first"] == 0, "{name}: detail is not neutral: {state}");
            } else {
                anyhow::ensure!(native["discovery"]["hero"] == "海岸日选"
                    && record["marks"]["disc-provider-menu"].is_null(), "{name}: unexpected home state");
            }
            anyhow::ensure!(transport()? == before, "{name}: visual navigation changed playback");
            records.push(record);
        }
        if !detail {
            tone(h, false, cx).await?;
        }
    }
    fs::write(out.join("receipt.json"), serde_json::to_vec_pretty(&json!({
        "completed":true, "hidden":true, "records":records, "transport":before,
    }))?)?;
    Ok(())
}

pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move|cx|{
        let result=async{
            let input:Value=serde_json::from_slice(&fs::read(std::env::var("TWILIGHT_GPUI_STREAMING_CSS_CASES")?)?)?;
            let cases=input["cases"].as_array().ok_or_else(||anyhow::anyhow!("streaming source cases absent"))?;
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            if input["rowInput"] == true {
                route(h,cx).await?;
                resize(h,hwnd,1180,cx).await?;
                ready(h,"sections",json!(3),cx).await?;
                pointer(h,"disc-hero-open","click",false,false,cx).await?;
                ready(h,"filtered",json!(225),cx).await?;
                let baseline=rt.app().playback().snapshot();
                pointer(h,"stream-row-1","click",true,false,cx).await?;
                ready(h,"selectedCount",json!(1),cx).await?;
                let key=super::super::lyrics_settings_probe::key;
                key(h,"space",cx)?;ready(h,"selectedCount",json!(0),cx).await?;
                key(h,"ctrl-space",cx)?;ready(h,"selectedCount",json!(1),cx).await?;
                for name in ["space","enter"] {
                    cx.update_window(h.into(),|_,w,cx|{
                        hidden(w)?;let stroke=gpui::Keystroke::parse(name)?;
                        w.dispatch_event(gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {keystroke:stroke.clone(),is_held:true,prefer_character_input:false}),cx);
                        w.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent {keystroke:stroke}),cx);
                        Ok::<_,anyhow::Error>(())
                    })??;
                    ready(h,"selectedCount",json!(1),cx).await?;
                }
                key(h,"shift-space",cx)?;ready(h,"selectedCount",json!(1),cx).await?;
                key(h,"ctrl-a",cx)?;ready(h,"selectedCount",json!(225),cx).await?;
                key(h,"escape",cx)?;ready(h,"selectedCount",json!(0),cx).await?;
                let after=rt.app().playback().snapshot();
                anyhow::ensure!(baseline.window.as_ref().map(|w|&w.queue)==after.window.as_ref().map(|w|&w.queue) && baseline.clock.state==after.clock.state,"detail row input changed queue");
                let info=snap(h,&out,"online-row-keyboard",&Value::Null,false,cx)?;
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"complete":true,"rowRetainsFocus":true,"keyCycles":true,"repeatIgnored":true,"ctrlA":225,"queuePreserved":true,"state":info["native"]["detail"]}))?)?;
                rt.app().prepare_shutdown()?;h.update(cx,|_,w,_|w.remove_window())?;return Ok::<_,anyhow::Error>(())
            }
            if std::env::var_os("TWILIGHT_GPUI_STREAMING_KEYFRAMES").is_some(){
                keyframes::exercise(h,&rt,&out,hwnd,cx).await?;
                rt.app().prepare_shutdown()?;h.update(cx,|_,w,_|w.remove_window())?;return Ok::<_,anyhow::Error>(())
            }
            if std::env::var_os("TWILIGHT_GPUI_STREAMING_MOTION").is_some(){
                motion::exercise(h,&rt,&out,hwnd,cx).await?;
                rt.app().prepare_shutdown()?;h.update(cx,|_,w,_|w.remove_window())?;return Ok::<_,anyhow::Error>(())
            }
            if input["parts"]==true {run_parts(h,&rt,&out,&input,hwnd,cx).await?;rt.app().prepare_shutdown()?;h.update(cx,|_,w,_|w.remove_window())?;return Ok::<_,anyhow::Error>(())}
            if input["visual"] == true {
                run_visual(h, &rt, &out, &input, hwnd, cx).await?;
                rt.app().prepare_shutdown()?;
                h.update(cx, |_, w, _| w.remove_window())?;
                return Ok::<_, anyhow::Error>(());
            }
            if input["switcher"].is_string() {
                run_switcher(h, &rt, &out, &input, hwnd, cx).await?;
                rt.app().prepare_shutdown()?;
                h.update(cx, |_, w, _| w.remove_window())?;
                return Ok::<_, anyhow::Error>(());
            }
            let source = source_cases(&input);
            resize(h,hwnd,1264,cx).await?;
            let mut records=vec![];let mut saved=String::new();
            for case in cases {
                let name=case["name"].as_str().unwrap();eprintln!("streaming-css: {name}");
                h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
                action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx).await?;
                let project:WorkshopProject=serde_json::from_value(case["project"].clone())?;
                event(h,Event::WorkshopImported(Ok(project.clone())),cx).await?;
                action(h,AppEvent::AppearanceTone(if case["tone"]=="dark"{ThemeTone::Dark}else{ThemeTone::PureWhite}),cx).await?;
                let surface=if case["surface"]=="streaming"{WorkshopSurface::StreamingHome}else{WorkshopSurface::StreamingLibrary};
                let state=match case["state"].as_str().unwrap(){"empty"=>WorkshopPreviewState::Empty,"loading"=>WorkshopPreviewState::Loading,"selected"=>WorkshopPreviewState::Selected,_=>WorkshopPreviewState::Normal};
                event(h,Event::WorkshopSelectSurface(surface),cx).await?;
                event(h,Event::WorkshopPreviewState(state),cx).await?;
                event(h,Event::WorkshopWidth(case["width"].as_u64().unwrap() as u16),cx).await?;
                event(h,Event::WorkshopTool(None),cx).await?;
                event(h,Event::WorkshopCanvasEditing(true),cx).await?;
                action(h,AppEvent::AppearancePart(AppearancePartId::Overview),cx).await?;
                preview_ready(h,surface,state,case["width"].as_u64().unwrap() as u16,cx).await?;
                let generation=h.update(cx,|app,_,_|app.appearance_domain.workshop_save_generation)?;
                event(h,Event::WorkshopSaveDraft(generation),cx).await?;
                let adopted=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
                let stored:WorkshopProject=serde_json::from_slice(&fs::read(rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{}.json",adopted.id)))?)?;
                anyhow::ensure!(stored.css==project.css,"streaming CSS save readback differs");saved=adopted.id;
                records.push(snap(h,&out,name,&case["computed"],true,cx)?);
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":false,"records":records}))?)?;
            }
            action(h,AppEvent::AppearancePreset(format!("workshop:{saved}")),cx).await?;
            anyhow::ensure!(h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.id==saved)?,"streaming saved project did not reopen");
            event(h,Event::WorkshopApply,cx).await?;
            route(h,cx).await?;resize(h,hwnd,1180,cx).await?;ready(h,"sections",json!(3),cx).await?;
            records.push(snap(h,&out,"live-home-baseline",source("live-home-baseline"),false,cx)?);
            show(h,"disc-card-全部-hot-0",cx).await?;records.push(snap(h,&out,"live-home-playlists",source("live-home-playlists"),false,cx)?);
            tone(h,true,cx).await?;records.push(snap(h,&out,"live-home-playlists-dark",source("live-home-playlists-dark"),false,cx)?);
            scroll(h,100000.,cx).await?;records.push(snap(h,&out,"live-home-dark",source("live-home-dark"),false,cx)?);tone(h,false,cx).await?;
            for width in [760,640,560]{resize(h,hwnd,width,cx).await?;let name=format!("live-home-{width}");records.push(snap(h,&out,&name,source(&name),false,cx)?);}
            resize(h,hwnd,1180,cx).await?;
            pointer(h,"disc-quick-0","move",false,false,cx).await?;records.push(snap(h,&out,"live-home-hover",&Value::Null,false,cx)?);
            pointer(h,"disc-quick-0","down",false,false,cx).await?;records.push(snap(h,&out,"live-home-active",&Value::Null,false,cx)?);
            pointer(h,"disc-quick-0","up",false,false,cx).await?;
            let mut queues=vec![queue(h,&rt,225,0,cx).await?];
            pointer(h,"disc-hero-open","click",false,false,cx).await?;ready(h,"filtered",json!(225),cx).await?;
            records.push(snap(h,&out,"live-detail-baseline",&Value::Null,false,cx)?);
            pointer(h,"stream-row-play-1","click",false,false,cx).await?;queues.push(queue(h,&rt,225,1,cx).await?);
            focus_control(h,"stream-recording-button-0",cx).await?;super::super::lyrics_settings_probe::key(h,"enter",cx)?;queues.push(queue(h,&rt,225,0,cx).await?);
            focus_control(h,"stream-recording-button-1",cx).await?;super::super::lyrics_settings_probe::key(h,"space",cx)?;queues.push(queue(h,&rt,225,1,cx).await?);
            records.push(snap(h,&out,"live-detail-keyboard-play",&Value::Null,false,cx)?);
            pointer(h,"stream-row-1","click",true,false,cx).await?;
            pointer(h,"stream-row-2","click",false,true,cx).await?;ready(h,"selectedCount",json!(2),cx).await?;
            show(h,"stream-batch-favorite",cx).await?;ready(h,"batchFavorite",json!(false),cx).await?;
            records.push(snap(h,&out,"live-detail-range-two",source("live-detail-range-two"),false,cx)?);
            pointer(h,"stream-batch-favorite","click",false,false,cx).await?;
            ready(h,"batchFavorite",json!(true),cx).await?;records.push(snap(h,&out,"live-detail-favorited",source("live-actions-favorited"),false,cx)?);
            pointer(h,"stream-batch-remove","click",false,false,cx).await?;
            records.push(snap(h,&out,"live-detail-remove-confirm",&Value::Null,false,cx)?);
            pointer(h,"stream-remove-cancel","click",false,false,cx).await?;ready(h,"selectedCount",json!(2),cx).await?;
            pointer(h,"stream-batch-remove","click",false,false,cx).await?;pointer(h,"stream-remove-confirm","click",false,false,cx).await?;
            ready(h,"selectedCount",json!(0),cx).await?;
            anyhow::ensure!(h.update(cx,|a,_,cx|{
                let state=a.discovery_pages.read(cx).observed_detail(cx);
                state["actions"]["notice"][1]==true && state["actions"]["notice"][0].as_str().is_some_and(|s|s.contains("不支持")&&s.contains("0/2"))
            })?,"provider removal without likeTrack must report failure");
            records.push(snap(h,&out,"live-detail-remove-unsupported",source("live-actions-remove-unsupported"),false,cx)?);
            pointer(h,"stream-row-1","click",true,false,cx).await?;pointer(h,"stream-row-2","click",false,true,cx).await?;
            ready(h,"batchFavorite",json!(true),cx).await?;
            show(h,"stream-batch-favorite",cx).await?;
            records.push(snap(h,&out,"live-detail-favorites-retained",source("live-actions-favorites-retained"),false,cx)?);
            pointer(h,"stream-batch-favorite","click",false,false,cx).await?;ready(h,"batchFavorite",json!(false),cx).await?;
            records.push(snap(h,&out,"live-detail-unfavorited",source("live-actions-unfavorited"),false,cx)?);
            pointer(h,"stream-selection-clear","click",false,false,cx).await?;
            pointer(h,"stream-row-title-1","click",false,false,cx).await?;
            anyhow::ensure!(h.update(cx,|a,_,cx|a.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::TrackInfo))?,"stream row title did not open TrackInfo");
            records.push(snap(h,&out,"live-track-info",&Value::Null,false,cx)?);super::super::lyrics_settings_probe::key(h,"escape",cx)?;
            scroll(h,100000.,cx).await?;pointer(h,"stream-detail-query","click",false,false,cx).await?;type_text(h,"Night Channel",cx)?;
            ready(h,"filtered",json!(37),cx).await?;records.push(snap(h,&out,"live-detail-filtered",source("live-detail-filtered"),false,cx)?);
            super::super::lyrics_settings_probe::key(h,"ctrl-a",cx)?;type_text(h,"no-such-meridian-title",cx)?;
            ready(h,"filtered",json!(0),cx).await?;records.push(snap(h,&out,"live-detail-filter-empty",source("live-detail-filter-empty"),false,cx)?);
            pointer(h,"stream-detail-clear","click",false,false,cx).await?;ready(h,"filtered",json!(225),cx).await?;
            pointer(h,"stream-detail-sort","click",false,false,cx).await?;pointer(h,"stream-detail-sort-title","click",false,false,cx).await?;
            ready(h,"filtered",json!(225),cx).await?;ready(h,"sort",json!("title"),cx).await?;
            records.push(snap(h,&out,"live-detail-title-sort",source("live-detail-title-sort"),false,cx)?);
            pointer(h,"stream-detail-direction","click",false,false,cx).await?;ready(h,"filtered",json!(225),cx).await?;
            records.push(snap(h,&out,"live-detail-title-desc",source("live-detail-title-desc"),false,cx)?);
            focus_control(h,"stream-detail-sort",cx).await?;super::super::lyrics_settings_probe::key(h,"end",cx)?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx,|a,_,cx|a.discovery_pages.read(cx).observed_detail(cx)["sort"]=="duration")?,"native sort End key did not select duration");
            pointer(h,"stream-detail-sort","click",false,false,cx).await?;pointer(h,"stream-detail-sort-default","click",false,false,cx).await?;
            ready(h,"filtered",json!(225),cx).await?;
            for width in [920,760,640]{resize(h,hwnd,width,cx).await?;scroll(h,100000.,cx).await?;let name=format!("live-detail-top-{width}");records.push(snap(h,&out,&name,source(&name),false,cx)?);}
            resize(h,hwnd,1180,cx).await?;h.update(cx,|app,_,cx|{app.discovery_pages.update(cx,|s,cx|{s.back(cx);});})?;frames(h,cx).await?;
            mode(&rt,"detail-loading",cx).await?;pointer(h,"disc-card-全部-hot-0","click",false,false,cx).await?;
            records.push(snap(h,&out,"live-playlist-initial-loading",source("live-playlist-initial-loading"),false,cx)?);mode(&rt,"normal",cx).await?;ready(h,"filtered",json!(211),cx).await?;
            // `filtered` becomes 211 before ListState has painted the reset
            // rows. GPUI discards wheel events while that reset is pending.
            // Start from a rendered row, not the edit field in the header.
            let first=show(h,"stream-row-play-0",cx).await?;
            scroll_at(h,-100000.,first[1]+first[3]/2.,cx).await?;
            let tail_scroll=h.update(cx,|a,_,cx|a.discovery_pages.read(cx).observed_detail(cx)["scroll"].clone())?;
            fs::write(out.join("tail-wheel.json"),serde_json::to_vec_pretty(&tail_scroll)?)?;
            anyhow::ensure!(tail_scroll["first"].as_u64().is_some_and(|row|row>=199),"playlist wheel did not reach the final page: {tail_scroll}");
            pointer(h,"stream-row-play-204","click",false,false,cx).await?;queues.push(queue(h,&rt,211,204,cx).await?);
            records.push(snap(h,&out,"live-playlist-tail-205",&Value::Null,false,cx)?);
            fs::write(out.join("queue-readback.json"),serde_json::to_vec_pretty(&queues)?)?;
            mode(&rt,"loading",cx).await?;restart_home(h,cx).await?;records.push(snap(h,&out,"live-home-initial-loading",source("live-home-initial-loading"),false,cx)?);mode(&rt,"normal",cx).await?;ready(h,"sections",json!(3),cx).await?;
            mode(&rt,"empty",cx).await?;restart_home(h,cx).await?;ready(h,"sections",json!(3),cx).await?;records.push(snap(h,&out,"live-home-empty-provider",source("live-home-empty-provider"),false,cx)?);
            mode(&rt,"error",cx).await?;restart_home(h,cx).await?;ready(h,"sections",json!(3),cx).await?;records.push(snap(h,&out,"live-home-error",source("live-home-error"),false,cx)?);
            wait_for_fixture_circuit(&rt,cx).await?;
            mode(&rt,"normal",cx).await?;pointer(h,"disc-home-retry","click",false,false,cx).await?;ready(h,"sections",json!(3),cx).await?;show(h,"disc-hero-play",cx).await?;records.push(snap(h,&out,"live-home-recovered",source("live-home-recovered"),false,cx)?);
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
            event(h,Event::WorkshopUninstall,cx).await?;route(h,cx).await?;ready(h,"sections",json!(3),cx).await?;
            anyhow::ensure!(cx.update(|cx|cx.global::<ActiveThemeState>().workshop_runtime.is_none()),"streaming CSS survived uninstall");
            records.push(snap(h,&out,"live-uninstalled",&Value::Null,false,cx)?);
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"records":records,"hidden":true,"input":"process-local native pointer and keyboard; no OS activation","queues":queues,"originalTailDefect":input["originalTailDefect"]}))?)?;
            rt.app().prepare_shutdown()?;h.update(cx,|_,w,_|w.remove_window())?;Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(error)=&result{
            let _=fs::write(out.join("failure.txt"),format!("{error:#}"));
            let _=snap(h,&out,"failure-streaming",&Value::Null,false,cx);
            let _=h.update(cx,|_,w,_|w.remove_window());
        }
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
