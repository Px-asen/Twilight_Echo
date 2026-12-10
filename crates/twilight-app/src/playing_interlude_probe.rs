use super::*;
use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point};
use twilight_pages::playing_music::InterludeSample;

async fn presented_snapshot(h: H, out: &Path, name: &str, cx: &mut gpui::AsyncApp) -> anyhow::Result<()> {
    let hwnd = h.update(cx, |_, w, _| {
        crate::capture::present_motion_fixture(w, 1264., 727.)?;
        Ok::<_, anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)
    })??;
    for _ in 0..3 {
        cx.update_window(h.into(), |_, w, cx| { w.refresh(); w.draw(cx).clear(cx); })?;
        cx.background_executor().timer(Duration::from_millis(45)).await;
    }
    let path = out.join(format!("{name}-hwnd.png"));
    let captured = cx.background_executor().spawn(async move {
        // This fixture uses an unaware HWND for exact CSS-pixel comparisons.
        // Match its DPI context on the capture worker as on the UI thread.
        use windows::Win32::UI::HiDpi::{GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext};
        let hwnd = windows::Win32::Foundation::HWND(hwnd as *mut _);
        let previous = unsafe { SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd)) };
        let result = crate::capture::capture_client_to_png(hwnd, &path);
        unsafe { SetThreadDpiAwarenessContext(previous); }
        result
    }).await;
    h.update(cx, |_, w, _| unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(crate::capture::extract_window_hwnd(w).unwrap(), windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
    })?;
    captured?;
    Ok(())
}

pub(super) async fn exercise(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<()> {
    use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand as C;
    let visible = h.update(cx, |a, _, _| a.shared.lock().unwrap().playing_page_open)?;
    if !visible {
        click(h, "pb-cover", cx)?;
    }
    settle_lyrics(h, 10, cx).await?;
    let mut records = Vec::new();
    let sample = |h: H, name: &str, t: f32, cx: &mut gpui::AsyncApp| -> anyhow::Result<Value> {
        let (marks, png) = cx.update_window(h.into(), |_, w, cx| {
            cx.set_global(InterludeSample(t));
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .values
                .remove("pm-interlude");
            w.refresh();
            w.draw(cx).clear(cx);
            let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let dots = a
                .values
                .get("pm-interlude")
                .and_then(|j| serde_json::from_str::<Value>(j).ok());
            let row = a
                .elements
                .get("pm-lrc-row-0")
                .and_then(|r| r.first())
                .copied();
            Ok::<_, anyhow::Error>((
                json!({"name":name,"dots":dots,"first":row,"dpi":w.scale_factor(),"inputKeyboard":w.last_input_was_keyboard(),"firstStyle":a.values.get("pm-lrc-style-0-1").and_then(|t|serde_json::from_str::<Value>(t).ok())}),
                w.render_to_image()?,
            ))
        })??;
        png.save(out.join(format!("{name}.png")))?;
        Ok(marks)
    };
    for (mode, t, name) in [
        ("full", 0., "mount"),
        ("full", 530., "stagger"),
        ("full", 900., "peak"),
        ("full", 1799., "loop"),
        ("reduced", 530., "reduced"),
        ("off", 900., "off"),
    ] {
        event(
            h,
            Event::SettingsCommand(C::SetMotionPreference(mode.into())),
            cx,
        )
        .await?;
        let s = sample(h, name, t, cx)?;
        anyhow::ensure!(
            s["dots"].as_array().is_some_and(|a| a.len() == 3),
            "{name} did not show intro at {}s: {s}",
            rt.app().playback().snapshot().clock.position
        );
        records.push(s);
        if matches!(name, "stagger" | "peak") { presented_snapshot(h, out, name, cx).await?; }
    }
    resize(h, 1264, 900, cx).await?;
    frames(h, cx).await?;
    records.push(sample(h, "tall", 0., cx)?);
    resize(h, 1264, 727, cx).await?;
    frames(h, cx).await?;
    let row = records.iter().find(|s| s["name"] == "off").unwrap()["first"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("first lyric missing"))?;
    let p = point(
        px((row[0].as_f64().unwrap() + row[2].as_f64().unwrap() * 0.5) as f32),
        px((row[1].as_f64().unwrap() + row[3].as_f64().unwrap() * 0.5) as f32),
    );
    let clock = || rt.app().playback().snapshot().clock.position;
    let initial = clock();
    let down = |cx: &mut gpui::AsyncApp| {
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: p,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: p,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        })
    };
    down(cx)?;
    frames(h, cx).await?;
    anyhow::ensure!(
        (initial - clock()).abs() < 0.02,
        "down alone sought: {}",
        clock()
    );
    cx.update_window(h.into(), |_, w, cx| {
        let outside = point(px(2.), px(3.));
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: outside,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: outside,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    frames(h, cx).await?;
    anyhow::ensure!((initial - clock()).abs() < 0.02, "cancelled click sought");
    // The pressed lyric retains keyboard focus even after the pointer has left it.
    super::super::super::lyrics_settings_probe::key(h, "enter", cx)?;
    frames(h, cx).await?;
    anyhow::ensure!(
        (clock() - 24.).abs() < 0.1,
        "keyboard activation did not seek first timed lyric, now {}",
        clock()
    );
    let sung = sample(h, "singing", 0., cx)?;
    anyhow::ensure!(sung["dots"].is_null(), "gap persisted over singing");
    anyhow::ensure!(sung["firstStyle"]["focusVisible"] == true && sung["firstStyle"]["outline"]["width"] == 2., "keyboard lyric outline missing: {sung}");
    presented_snapshot(h, out, "singing", cx).await?;
    let active = clock();
    seek(h, 30., cx).await?;
    records.push(sample(h, "between", 0., cx)?);
    click(h, "pm-lrc-row-1", cx)?;
    frames(h, cx).await?;
    anyhow::ensure!(
        (clock() - 48.).abs() < 0.1,
        "row click did not seek 48s: {}",
        clock()
    );
    fs::write(
        out.join("interlude.json"),
        serde_json::to_vec_pretty(
            &json!({"samples":records,"singing":sung,"clockBefore":initial,"keySeek":active,"clickedSeek":clock(),"cancelRetained":true}),
        )?,
    )?;
    rt.app().prepare_shutdown()?;
    Ok(())
}
