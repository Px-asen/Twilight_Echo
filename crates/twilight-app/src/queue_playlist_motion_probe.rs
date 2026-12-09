//! The queue picker uses Vue's CSS opacity transition, including keyboard entry.
use super::*;
use serde_json::Value;
use std::time::Instant;
use twilight_ui::overlays::ToastKind;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic, IsWindowVisible};

fn click(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    super::super::drawer_motion_probe::click(h, id, cx)
}
async fn draw(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    cx.update_window(h.into(), |_, w, cx| {
        let hwnd = crate::capture::extract_window_hwnd(w).unwrap();
        let foreground = unsafe { GetForegroundWindow() };
        let shown = unsafe { IsWindowVisible(hwnd) }.as_bool();
        let minimized = unsafe { IsIconic(hwnd) }.as_bool();
        anyhow::ensure!(
            w.is_visible() && shown && !minimized && foreground != hwnd,
            "queue motion window invalid: cached={:?}, win32_shown={shown}, minimized={minimized}, hwnd={hwnd:?}, foreground={foreground:?}, private_desktop={:?}",
            w.visibility(), std::env::var_os("TWILIGHT_GPUI_PRIVATE_DESKTOP")
        );
        w.refresh();
        w.draw(cx).clear(cx);
        let raw = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .values
            .get("dialog-motion");
        Ok::<_, anyhow::Error>(
            raw.and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(Value::Null),
        )
    })?
}
async fn settle(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..10 {
        draw(h, cx).await?;
        cx.background_executor()
            .timer(Duration::from_millis(35))
            .await;
    }
    Ok(())
}
async fn trace(
    h: H,
    out: &Path,
    name: &str,
    reverse: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut frames = Vec::new();
    let mut reversed = false;
    loop {
        let mut state = draw(h, cx).await?;
        state["ms"] = json!(start.elapsed().as_secs_f64() * 1000.);
        let intermediate = state["pose"][0]
            .as_f64()
            .is_some_and(|a| a > 0.02 && a < 0.8);
        if reverse && !reversed && state["open"] == true && intermediate {
            click(h, "queue-pl-close", cx)?;
            // The isolated screenshot runner can occupy the UI thread for
            // most of a frame. Dispatch the events produced by the real click
            // through the production owner before its 50 ms polling ticker;
            // otherwise measuring the render can delay the close past enter.
            h.update(cx, |app, w, cx| {
                let events: Vec<_> = app.event_queue.lock().unwrap().drain(..).collect();
                for event in events {
                    app.dispatch_app_event(event, w, cx);
                }
            })?;
            reversed = true;
        }
        state["reverseRequested"] = json!(reversed);
        // GPU readback can cost most of the 180 ms transition. Keep sampling
        // and delivering the actual close click until the leave is observed;
        // the separate enter trace already captures the opening pixels.
        let capture = !reverse || reversed && state["open"] == false;
        let (image, notices) =
            h.update(cx, |v, w, _| {
                Ok::<_, anyhow::Error>((
                if capture { Some(w.render_to_image()?) } else { None },
                v.notice_store
                    .history()
                    .iter()
                    .map(|n| json!({"kind":format!("{:?}",n.kind),"message":n.message.to_string()}))
                    .collect::<Vec<_>>(),
            ))
            })??;
        state["notices"] = json!(notices);
        frames.push((state.clone(), image));
        if start.elapsed() > Duration::from_millis(520)
            && frames.len() > 3
            && state["moving"] != true
            || start.elapsed() > Duration::from_secs(2)
        {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(6))
            .await;
    }
    let mut states = Vec::new();
    for (i, (mut state, image)) in frames.into_iter().enumerate() {
        if let Some(image) = image {
            let file = format!("{name}-{i:02}.png");
            image.save(out.join(&file))?;
            state["file"] = file.into();
        }
        states.push(state);
    }
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&states)?,
    )?;
    if reverse {
        anyhow::ensure!(reversed, "no enter phase available to reverse");
    }
    Ok(states)
}
fn has_middle(states: &[Value], open: bool) -> bool {
    states
        .iter()
        .any(|s| s["open"] == open && s["pose"][0].as_f64().is_some_and(|a| a > 0.01 && a < 0.99))
}
fn css_curve_matches(states: &[Value], open: bool) -> anyhow::Result<()> {
    let mut checked = 0;
    for state in states
        .iter()
        .filter(|s| s["id"] == "queue-playlist" && s["moving"] == true && s["open"] == open)
    {
        anyhow::ensure!(
            state["pose"][1] == 1. && state["grouped"] == true,
            "picker scaled or split opacity: {state}"
        );
        let duration = state["duration"].as_f64().unwrap();
        anyhow::ensure!(
            (duration - 180.).abs() < 0.001,
            "wrong CSS duration: {state}"
        );
        let t = (state["elapsed"].as_f64().unwrap() / 180.) as f32;
        let eased = twilight_ui::CubicBezier {
            x1: 0.25,
            y1: 0.1,
            x2: 0.25,
            y2: 1.,
        }
        .sample(t);
        let expected = if open { eased } else { 1. - eased };
        anyhow::ensure!(
            (state["pose"][0].as_f64().unwrap() - f64::from(expected)).abs() < 0.0001,
            "CSS curve mismatch: {state}"
        );
        checked += 1;
    }
    anyhow::ensure!(checked > 0, "no CSS samples");
    Ok(())
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    chosen: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    rt.app()
        .update_settings(|s| s.motion_preference = twilight_core::MotionPreference::Full)?;
    h.update(cx, |v, w, cx| {
        v.sync_shell_chrome(cx);
        crate::capture::present_motion_fixture(w, 1264., 727.)
    })??;
    // Showing queues WM_SHOWWINDOW's GPUI visibility update. Yield via the same
    // resize handshake used by the other native motion probes before drawing.
    super::super::navigation_motion_probe::resize(h, 1264., 727., cx).await?;
    settle(h, cx).await?;
    let opener = format!("q-playlist-{chosen}");
    click(h, &opener, cx)?;
    let first = trace(h, out, "first-open", false, cx).await?;
    anyhow::ensure!(!has_middle(&first, true) && first.last().unwrap()["pose"][0] == 1.);
    anyhow::ensure!(first.iter().all(|s| s["moving"] != true));
    click(h, "queue-pl-close", cx)?;
    let first_leave = trace(h, out, "first-leave", false, cx).await?;
    anyhow::ensure!(has_middle(&first_leave, false) && first_leave.last().unwrap()["id"].is_null());
    css_curve_matches(&first_leave, false)?;
    click(h, &opener, cx)?;
    let enter = trace(h, out, "enter", false, cx).await?;
    anyhow::ensure!(has_middle(&enter, true) && enter.last().unwrap()["pose"][0] == 1.);
    css_curve_matches(&enter, true)?;
    click(h, "queue-pl-close", cx)?;
    let leave = trace(h, out, "leave", false, cx).await?;
    anyhow::ensure!(has_middle(&leave, false) && leave.last().unwrap()["id"].is_null());
    anyhow::ensure!(
        leave
            .iter()
            .any(|s| s["retained"] == 2 && s["shield"] == true)
    );
    css_curve_matches(&leave, false)?;
    click(h, &opener, cx)?;
    let reverse = trace(h, out, "reverse", true, cx).await?;
    anyhow::ensure!(reverse.last().unwrap()["id"].is_null());
    anyhow::ensure!(
        reverse
            .iter()
            .any(|s| s["open"] == false
                && s["duration"].as_f64().is_some_and(|d| d > 0. && d < 180.)),
        "reversal was not shortened"
    );
    // Native button activation must keep the source CSS fade on keyboard entry too.
    super::focused(cx, &format!("q-focused-playlist-{chosen}"))?;
    cx.update_window(h.into(), |_, w, cx| {
        let stroke = gpui::Keystroke::parse("enter").unwrap();
        w.dispatch_keystroke(stroke.clone(), cx);
        w.dispatch_event(
            gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }),
            cx,
        );
    })?;
    let keyboard = trace(h, out, "keyboard-enter", false, cx).await?;
    anyhow::ensure!(has_middle(&keyboard, true));
    css_curve_matches(&keyboard, true)?;
    let index = h
        .update(cx, |v, _, cx| {
            v.dialogs_host
                .read(cx)
                .model
                .queue_add_to_playlist
                .local_playlists
                .iter()
                .position(|p| p.id == "queue-selection")
        })?
        .unwrap();
    click(h, &format!("queue-pl-local-{index}"), cx)?;
    let saved = trace(h, out, "added-leave", false, cx).await?;
    anyhow::ensure!(has_middle(&saved, false) && saved.last().unwrap()["id"].is_null());
    super::notice(h, ToastKind::Success, "已添加到歌单「Queue selection」", cx)?;
    anyhow::ensure!(personal::get_playlist_items(rt.app().db(), "queue-selection")?.len() == 1);
    click(h, "tb-notifications", cx)?;
    settle(h, cx).await?;
    h.update(cx, |v, w, cx| {
        anyhow::ensure!(v.dialogs_host.read(cx).model.task_center_open);
        w.render_to_image()?.save(out.join("added-center.png"))?;
        Ok::<_, anyhow::Error>(())
    })??;
    click(h, "tb-notifications", cx)?;
    settle(h, cx).await?;
    if !h.update(cx, |v, _, cx| v.shell.read(cx).model.queue.open)? {
        click(h, "pb-queue", cx)?;
        settle(h, cx).await?;
    }
    for (label, preference) in [
        ("reduced", twilight_core::MotionPreference::Reduced),
        ("off", twilight_core::MotionPreference::Off),
    ] {
        rt.app()
            .update_settings(|s| s.motion_preference = preference)?;
        h.update(cx, |v, _, cx| v.sync_shell_chrome(cx))?;
        click(h, &opener, cx)?;
        let states = trace(h, out, &format!("{label}-enter"), false, cx).await?;
        anyhow::ensure!(!has_middle(&states, true) && states.last().unwrap()["pose"][0] == 1.);
        click(h, "queue-pl-close", cx)?;
        let states = trace(h, out, &format!("{label}-leave"), false, cx).await?;
        anyhow::ensure!(!has_middle(&states, false) && states.last().unwrap()["id"].is_null());
    }
    anyhow::ensure!(rt.app().playback().snapshot().clock.state == PlaybackTransportState::Paused);
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(
            &json!({"firstMountImmediate":true,"enter":true,"leave":true,"cssEase180":true,"groupedOpacity":true,"noScale":true,"rapidReverse":true,"keyboardEnter":true,"addedNotice":true,"reduced":true,"off":true,"paused":true}),
        )?,
    )?;
    Ok(())
}
