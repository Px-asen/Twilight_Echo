//! One continuous stream. Only our own static companion ever takes focus from the player.
use super::*;
use crate::capture::extract_window_hwnd;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{
        DWM_CLOAKED_APP, DWMWA_CLOAK, DWMWA_CLOAKED, DwmGetWindowAttribute, DwmSetWindowAttribute,
    },
    UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic, IsWindowVisible},
};

fn hwnd(w: &gpui::Window) -> anyhow::Result<HWND> {
    extract_window_hwnd(w).ok_or_else(|| anyhow::anyhow!("missing tour HWND"))
}

fn set_cloak(w: &gpui::Window, enabled: bool) -> anyhow::Result<()> {
    let value = i32::from(enabled);
    unsafe {
        DwmSetWindowAttribute(
            hwnd(w)?,
            DWMWA_CLOAK,
            (&raw const value).cast(),
            size_of_val(&value) as u32,
        )?;
    }
    Ok(())
}

fn check_window(w: &gpui::Window, focused: bool, hidden: bool) -> anyhow::Result<u32> {
    let main = hwnd(w)?;
    let mut mask = 0u32;
    unsafe {
        DwmGetWindowAttribute(
            main,
            DWMWA_CLOAKED,
            (&raw mut mask).cast(),
            size_of_val(&mask) as u32,
        )?;
        anyhow::ensure!(IsWindowVisible(main).as_bool() && !IsIconic(main).as_bool());
        anyhow::ensure!(
            (GetForegroundWindow() == main) == focused,
            "foreground changed"
        );
    }
    anyhow::ensure!(
        w.is_window_active() == focused && w.is_visible() != hidden,
        "GPUI active={}, visible={}, DWM={mask}",
        w.is_window_active(),
        w.is_visible()
    );
    anyhow::ensure!(
        mask == if hidden { DWM_CLOAKED_APP } else { 0 },
        "DWM mask={mask}"
    );
    Ok(mask)
}

pub(super) async fn measure(
    main: MainWindow,
    rt: &TwilightRuntime,
    bridge: &Bridge,
    mut report: Value,
    path: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let frames = &bridge.frames;
    let companion = open_companion(cx)?;
    let pb = rt.app().playback();
    let viewport = main.update(cx, |_, w, _| w.viewport_size())?;
    let hz = report["refreshHz"]
        .as_f64()
        .ok_or_else(|| anyhow::anyhow!("no refresh rate"))?;
    report["mode"] = json!("audio-focus");
    report["complete"] = json!(false);
    report["phases"] = json!([]);
    let mut passed = true;
    let origin = Instant::now();
    let initial = pb.snapshot().clock.position;
    let initial_frames = frames.load(Ordering::Relaxed);
    for (name, seconds) in [
        ("foreground", 4),
        ("inactive", 8),
        ("cloaked", 4),
        ("uncloaked", 4),
        ("reactivated", 4),
    ] {
        let focused = matches!(name, "foreground" | "reactivated");
        let hidden = name == "cloaked";
        let transition = Instant::now();
        let prior = main.update(cx, |_, w, _| w.frame_duration_snapshot().presents)?;
        match name {
            "inactive" => {
                main.update(cx, |_, w, _| check_window(w, true, false))??;
                companion.update(cx, |_, w, _| w.activate_window())?;
            }
            "cloaked" | "uncloaked" | "reactivated" => {
                companion.update(cx, |_, w, _| check_window(w, true, false))??;
                main.update(cx, |_, w, _| {
                    if name == "reactivated" {
                        w.activate_window();
                        Ok(())
                    } else {
                        set_cloak(w, hidden)
                    }
                })??;
            }
            _ => {}
        }
        // No refresh() here: the platform must notice uncloak and restart presentation itself.
        let settled = async {
            loop {
                cx.background_executor().timer(Duration::from_millis(10)).await;
                let ready = main.update(cx, |_, w, _| {
                    (hidden || w.frame_duration_snapshot().presents > prior)
                        && w.is_window_active() == focused && w.is_visible() != hidden
                })?;
                if ready {
                    break;
                }
                anyhow::ensure!(transition.elapsed() < Duration::from_secs(1), "{name} timeout");
            }
            let transition_ms = transition.elapsed().as_secs_f64() * 1000.;
            cx.background_executor().timer(Duration::from_millis(
                if name == "foreground" { 1500 } else { 400 }
            )).await;
            let mut journal = cx.update(|cx| cx.foreground_journal().collector());
            let before = main.update(cx, |_, w, _| w.frame_duration_snapshot())?;
            let pos = pb.snapshot().clock.position;
            let base = frames.load(Ordering::Relaxed);
            let cpu = cpu::Sample::start(Some(bridge.driver.as_handle()))?;
            let start = Instant::now();
            let mut checks = 0;
            let mut mask;
            loop {
                companion.update(cx, |_, w, _| check_window(w, !focused, false))??;
                mask = main.update(cx, |v, w, cx| {
                    anyhow::ensure!(w.viewport_size() == viewport, "viewport changed");
                    anyhow::ensure!(v.shell.read(cx).model.window.immersive, "left player");
                    check_window(w, focused, hidden)
                })??;
                checks += 1;
                if start.elapsed() >= Duration::from_secs(seconds) {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
            let elapsed = start.elapsed().as_secs_f64();
            let decoded = (frames.load(Ordering::Relaxed) - base) as f64 / 48000.;
            let end = pb.snapshot().clock.position;
            let (after, ui) = main.update(cx, |v, w, cx| {
                (w.frame_duration_snapshot(), v.playing_music.read(cx).model.position_sec)
            })?;
            let mut phase = phase_delta(before, after)?;
            phase["cpu"] = cpu.finish()?;
            phase["submissionTiming"] = submission_timing(&journal.collect_unseen(), main.into());
            let rate = |n: &Value| n.as_u64().unwrap() as f64 / elapsed;
            let callbacks = rate(&phase["callbacks"]);
            let draws = rate(&phase["drawMs"]["samples"]);
            let presents = rate(&phase["presents"]);
            let cadence = if hidden {
                callbacks == 0. && draws == 0. && presents == 0.
            } else if focused {
                draws >= hz * 0.75 && presents >= hz * 0.75
            } else {
                (22. ..=33.).contains(&draws) && (22. ..=33.).contains(&presents)
                    && callbacks <= 75.
            };
            let audio = (end - pos - elapsed).abs() < 0.5 && (decoded - elapsed).abs() < 0.5
                && (hidden || (ui - end).abs() < 0.5);
            phase["name"] = json!(name);
            phase["complete"] = json!(cadence && audio);
            phase["window"] = json!({"checks":checks, "active":focused, "visible":!hidden,
                "foreground":if focused {"main"} else {"companion"}, "cloakMask":mask,
                "viewport":[viewport.width.as_f32(),viewport.height.as_f32()], "transitionMs":transition_ms});
            phase["playback"] = json!({"elapsed":elapsed,"position":[pos,end],
                "uiPosition":ui,"nonSilentSec":decoded,"complete":audio});
            phase["rates"] = json!({"callbacks":callbacks,"draws":draws,"presents":presents,"complete":cadence});
            Ok::<_, anyhow::Error>(phase)
        }.await;
        if hidden && settled.is_err() {
            let _ = main.update(cx, |_, w, _| set_cloak(w, false));
        }
        let phase = settled.map_err(|e| anyhow::anyhow!("{name}: {e:#}"))?;
        println!("{name}: {} {}", phase["rates"], phase["playback"]);
        passed &= phase["complete"] == true;
        report["phases"].as_array_mut().unwrap().push(phase);
        fs::write(path, serde_json::to_vec_pretty(&report)?)?;
    }
    let total = origin.elapsed().as_secs_f64();
    let played = pb.snapshot().clock.position - initial;
    let decoded = (frames.load(Ordering::Relaxed) - initial_frames) as f64 / 48000.;
    report["stream"] = json!({"elapsed":total,"progress":played,"nonSilentSec":decoded});
    report["complete"] =
        json!(passed && (total - played).abs() < 0.5 && (total - decoded).abs() < 0.5);
    fs::write(path, serde_json::to_vec_pretty(&report)?)?;
    main.update(cx, |_, w, _| w.render_to_image())??
        .save(path.with_file_name("reactivated.png"))?;
    Ok(())
}
