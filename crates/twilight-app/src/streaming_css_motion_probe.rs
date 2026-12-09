//! Paired production capture: real pointer input, two simultaneously painted panels,
//! retained tab scrolling and fast reversal. The fixture window never takes focus.
use super::*;
use gpui::{MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};

pub(super) fn click_at(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| click_live(w, id, cx))?
}
fn click_live(w: &mut Window, id: &str, cx: &mut App) -> anyhow::Result<()> {
    let a = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
    let prefix = format!("window:{:?}:{id}", w.window_handle().window_id());
    let b = a
        .get(&prefix)
        .or_else(|| a.get(id))
        .and_then(|v| v.first())
        .with_context(|| format!("missing {id}"))?;
    let p = gpui::point(px(b[0] + b[2] * 0.51), px(b[1] + b[3] * 0.5));
    anyhow::ensure!(
        p.y > px(0.) && p.y < w.viewport_size().height,
        "{id} not clickable: {b:?}"
    );
    w.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: p,
            ..Default::default()
        }),
        cx,
    );
    w.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            position: p,
            button: gpui::MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    w.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position: p,
            button: gpui::MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    Ok(())
}
async fn wait(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.background_executor()
        .timer(Duration::from_millis(390))
        .await;
    cx.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(())
}
async fn sequence(
    h: H,
    out: &Path,
    name: &str,
    key: &str,
    reverse: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut rows = vec![];
    let mut reversed = false;
    let mut last_image_pose = Value::Null;
    let mut last_direction = Value::Null;
    let mut saw_motion = false;
    loop {
        let (mut state, pix) = cx.update_window(h.into(), |_, w, cx| {
            anyhow::ensure!(
                w.is_visible()
                    && unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                        != crate::capture::extract_window_hwnd(w).unwrap()
            );
            // Observe committed production frames. Forcing a full refresh here
            // evicts unrelated view caches and can consume the entire short transition.
            let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let mut state: Value =
                serde_json::from_str(a.values.get(key).context("transition did not paint")?)?;
            state["ms"] = (start.elapsed().as_secs_f64() * 1000.).into();
            let alpha = state["in"][2].as_f64().unwrap_or(1.);
            if reverse
                && !reversed
                && state["direction"]
                    == if name == "reopen" {
                        "Some(Back)"
                    } else {
                        "Some(Forward)"
                    }
                && alpha > 0.005
                && alpha < 0.95
            {
                // Input precedes the expensive readback of the very same displayed frame.
                click_live(
                    w,
                    if name == "reopen" {
                        "disc-hero-open"
                    } else {
                        "tb-back"
                    },
                    cx,
                )?;
                reversed = true;
            }
            let capture = state["in"] != last_image_pose
                && (state["direction"] != last_direction
                    || (alpha > 0.005 && alpha < 0.985)
                    || state["moving"] == false);
            let pix = if capture {
                last_image_pose = state["in"].clone();
                last_direction = state["direction"].clone();
                Some(w.render_to_image()?)
            } else {
                None
            };
            Ok::<_, anyhow::Error>((state, pix))
        })??;
        state["scroll"] = h
            .update(cx, |app, _, cx| {
                app.discovery_pages.read(cx).observed_scroll()
            })?
            .into();
        saw_motion |= state["moving"] == true;
        let landed = saw_motion
            && state["moving"] == false
            && (!reverse || reversed)
            && match name {
                "back" | "reverse" => state["detail"].is_null(),
                _ => state["detail"].is_string(),
            };
        rows.push((state, pix));
        if landed || start.elapsed() > Duration::from_secs(5) {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(5))
            .await;
    }
    let mut records = vec![];
    for (i, (mut s, p)) in rows.into_iter().enumerate() {
        let filename = format!("{name}-{i:02}.png");
        if let Some(p) = p {
            p.save(out.join(&filename))?;
            s["file"] = filename.into();
        }
        records.push(s);
    }
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&records)?,
    )?;
    let end = &records.last().unwrap();
    anyhow::ensure!(end["moving"] == false, "{name} never settled: {end}");
    let sign = if name == "back" || name == "reopen" {
        -1.
    } else {
        1.
    };
    anyhow::ensure!(
        records
            .iter()
            .any(|s| s["in"][0].as_f64().unwrap_or(0.) * sign > 0.01
                && s["in"][2].as_f64().is_some_and(|a| a > 0.001 && a < 0.999)
                && s["out"].is_array()),
        "{name} missing layered movement"
    );
    if reverse {
        anyhow::ensure!(
            reversed
                && if name == "reopen" {
                    end["direction"] == "Some(Forward)" && end["detail"].is_string()
                } else {
                    end["direction"] == "Some(Back)" && end["detail"].is_null()
                },
            "reversal dropped: {end}"
        )
    }
    Ok(records)
}
pub(super) async fn exercise(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    hwnd: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    resize(h, hwnd, 1180, cx).await?;
    let pin_only = std::env::var("TWILIGHT_GPUI_STREAMING_MOTION").as_deref() == Ok("pin");
    let manual_only = std::env::var("TWILIGHT_GPUI_STREAMING_MOTION").as_deref() == Ok("manual");
    if !manual_only {
        route(h, cx).await?;
        ready(h, "sections", json!(3), cx).await?;
    }
    rt.app()
        .update_settings(|s| s.motion_preference = twilight_core::MotionPreference::Full)?;
    h.update(cx, |app, w, cx| {
        app.sync_shell_chrome(cx);
        crate::capture::present_motion_fixture(w, 1180., 727.)
    })??;
    crate::app_controller::navigation_motion_probe::resize(h, 1180., 727., cx).await?;
    wait(h, cx).await?;
    let mut scroll = 0.;
    if !manual_only {
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(530.), px(450.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-83.))),
                    ..Default::default()
                }),
                cx,
            );
        })?;
        wait(h, cx).await?;
        scroll = h.update(cx, |a, _, cx| a.discovery_pages.read(cx).observed_scroll())?;
        anyhow::ensure!(scroll >= 40., "list was not scrolled: {scroll}");
        for (id, name, reverse) in [
            ("disc-hero-open", "forward", false),
            ("tb-back", "back", false),
            ("disc-hero-open", "reverse", true),
            ("disc-hero-open", "prepare-reopen", false),
            ("tb-back", "reopen", true),
        ] {
            if pin_only && name == "reverse" {
                break;
            }
            click_at(h, id, cx)?;
            let rows = sequence(h, out, name, "streaming-discovery-motion", reverse, cx).await?;
            let last = rows.last().unwrap();
            anyhow::ensure!(
                if matches!(name, "forward" | "prepare-reopen" | "reopen") {
                    last["detail"].is_string()
                } else {
                    last["detail"].is_null()
                        && (last["scroll"].as_f64().unwrap() - f64::from(scroll)).abs() < 0.6
                },
                "{name} bad landing {last}"
            );
        }
    }
    if pin_only {
        for k in ["forward", "back"] {
            let frames: Vec<Value> =
                serde_json::from_slice(&fs::read(out.join(format!("{k}.json")))?)?;
            anyhow::ensure!(
                frames
                    .iter()
                    .any(|s| s["outPinY"].as_f64().is_some_and(|y| y > 600.)),
                "{k} source snapshot not pinned after flow"
            );
        }
        fs::write(
            out.join("receipt.json"),
            serde_json::to_vec_pretty(
                &json!({"completed":true,"retainedScroll":scroll,"cases":["forward","back"]}),
            )?,
        )?;
        return Ok(());
    }
    twilight_core::twilight_db::personal::upsert_playlist(
        rt.app().db(),
        "motion-manual",
        "海岸收藏",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &[],
    )?;
    h.update(cx, |app, _, cx| {
        app.navigate_to_page("playlists", cx);
        app.handle_local_action(LocalPagesAction::SetPlaylistSearch(String::new()), cx);
        app.refresh_playlist_shelf(cx);
    })?;
    for _ in 0..16 {
        wait(h, cx).await?;
        if cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key("pl-card-motion-manual")
        }) {
            break;
        }
    }
    click_at(h, "pl-card-motion-manual", cx)?;
    let local = sequence(h, out, "manual", "main-route-motion", false, cx).await?;
    anyhow::ensure!(
        local.last().unwrap()["detail"] == "motion-manual",
        "local manual card did not open: {:?}",
        local.last()
    );
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"completed":true,"retainedScroll":(!manual_only).then_some(scroll),"viewport":[1180,727],"cases":if manual_only{vec!["manual"]}else{vec!["forward","back","reverse","reopen","manual"]}}),
        )?,
    )?;
    Ok(())
}
