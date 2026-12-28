//! Measure the normal presentation path. No synchronous draws, image readbacks or audio devices.
use super::*;
use gpui::{AppContext as _, AsyncApp, FrameDurationSnapshot, WindowHandle, px, size};
use serde_json::{Value, json};

type MainWindow = WindowHandle<TwilightDesktopApp>;

pub fn run_motion_tour(dir: PathBuf) -> anyhow::Result<()> {
    fs::create_dir(&dir)?;
    let report = dir.join("motion.json");
    let destination = report.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        crate::fonts::register_bundled_fonts(cx).expect("packaged fonts");
        let mut options = main_window_options(cx);
        options.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::centered(
            None,
            size(px(1280.), px(820.)),
            cx,
        )));
        let handle = cx
            .open_window_sync(options, |win, cx| {
                cx.new(|cx| TwilightDesktopApp::build_session(true, win, cx))
            })
            .expect("motion tour window");
        cx.activate(true);
        cx.spawn(async move |cx| {
            let result = measure(handle, cx).await.and_then(|report| {
                fs::write(destination, serde_json::to_vec_pretty(&report)?)?;
                Ok(())
            });
            if let Err(error) = result {
                eprintln!("motion tour: {error:#}");
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let data: Value = serde_json::from_slice(&fs::read(&report)?)?;
    println!("{}", report.display());
    anyhow::ensure!(
        data["complete"] == true,
        "incomplete animation samples; check focus and window resize in the report"
    );
    Ok(())
}

async fn measure(handle: MainWindow, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    handle.update(cx, |app, win, cx| {
        app.apply_tour_scene(TourSceneId::HomeDark, win, cx);
        win.activate_window();
        cx.notify();
    })?;
    cx.background_executor()
        .timer(Duration::from_millis(1000))
        .await;
    let mut report = handle.update(cx, |_, win, cx| {
        json!({
            "platform": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "gpu": win.gpu_specs(), "debugAssertions": cfg!(debug_assertions),
            "scale": win.scale_factor(), "reduceMotion": cx.reduce_motion(),
            "refreshHz": win.refresh_interval(cx).map(|d| 1. / d.as_secs_f64()),
            "measurement": "GPUI active animation present intervals, not display scanout",
        })
    })?;
    let mut phases = Vec::new();
    for (name, duration_ms) in [
        ("open-player", 1200),
        ("lyrics", 10000),
        ("resize", 2400),
        ("close-player", 1200),
    ] {
        let (before, initial, mut focused) = handle.update(cx, |app, win, cx| {
            let start = win.frame_duration_snapshot();
            if name == "open-player" {
                app.apply_tour_scene(TourSceneId::PlayingMusicLyrics, win, cx);
                cx.notify();
            } else if name == "close-player" {
                app.set_playing_page_open(false, cx);
                cx.notify();
            }
            (start, win.viewport_size(), win.is_window_active())
        })?;
        let start = Instant::now();
        let duration = Duration::from_millis(duration_ms);
        let mut min_width = initial.width.as_f32();
        let mut max_width = min_width;
        while start.elapsed() < duration {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            let elapsed = start.elapsed().as_secs_f64();
            handle.update(cx, |app, win, cx| {
                focused &= win.is_window_active();
                let width = win.viewport_size().width.as_f32();
                min_width = min_width.min(width);
                max_width = max_width.max(width);
                if name == "lyrics" || name == "resize" {
                    // Use the production 50 ms transport cadence. GPUI owns animation ticks.
                    let position = if name == "lyrics" { 9.5 } else { 19.5 } + elapsed;
                    app.playing_music.update(cx, |page, cx| {
                        page.model.position_sec = position;
                        page.model.is_playing = true;
                        cx.notify();
                    });
                    app.shell.update(cx, |shell, cx| {
                        shell.model.playback.position_sec = position;
                        shell.model.playback.is_playing = true;
                        cx.notify();
                    });
                }
                if name == "resize" {
                    let t = (elapsed / duration.as_secs_f64()).min(1.) as f32;
                    let amount = (t * std::f32::consts::PI).sin().powi(2);
                    win.resize(size(
                        initial.width - px((240. * amount).round()),
                        initial.height - px((80. * amount).round()),
                    ));
                }
            })?;
        }
        let after = handle.update(cx, |_, win, _| win.frame_duration_snapshot())?;
        let mut phase = phase_delta(before, after)?;
        phase["name"] = json!(name);
        phase["elapsedMs"] = json!(start.elapsed().as_millis());
        phase["initialViewport"] = json!([initial.width.as_f32(), initial.height.as_f32()]);
        phase["widthRange"] = json!([min_width, max_width]);
        phase["focused"] = json!(focused);
        phase["complete"] = json!(
            focused
                && phase["presentMs"]["samples"].as_u64().unwrap_or(0) >= 2
                && (name != "resize" || max_width - min_width > 32.)
        );
        phases.push(phase);
    }
    report["complete"] = json!(phases.iter().all(|p| p["complete"] == true));
    report["phases"] = Value::Array(phases);
    Ok(report)
}

fn phase_delta(
    before: FrameDurationSnapshot,
    mut after: FrameDurationSnapshot,
) -> anyhow::Result<Value> {
    let mut result = json!({});
    for (key, old, new) in [
        (
            "drawMs",
            before.draw_duration_histogram,
            &mut after.draw_duration_histogram,
        ),
        (
            "presentMs",
            before.present_interval_histogram,
            &mut after.present_interval_histogram,
        ),
    ] {
        new.subtract(&old)?;
        let ms = |quantile| {
            (!new.is_empty()).then(|| new.value_at_quantile(quantile) as f64 / 1_000_000.)
        };
        result[key] = json!({"samples": new.len(), "p50": ms(0.50), "p95": ms(0.95), "p99": ms(0.99), "max": ms(1.)});
    }
    result["displays"] = Value::Array(
        after
            .by_refresh_interval
            .iter()
            .filter_map(|frames| {
                let delta = before
                    .by_refresh_interval
                    .iter()
                    .find(|prev| prev.refresh_interval == frames.refresh_interval)
                    .map(|prev| frames.since(prev));
                let data = delta.as_ref().unwrap_or(frames);
                (data.frames_drawn > 0).then(|| {
                    json!({
                        "refreshHz": data.refresh_interval.map(|d| 1. / d.as_secs_f64()),
                        "draws": data.frames_drawn, "unmeasured": data.frames_unmeasured,
                        "onTime": data.frames_on_time, "late": data.frames_late,
                        "missedRefreshes": data.refresh_interval.map(|_| data.missed_refreshes),
                    })
                })
            })
            .collect(),
    );
    Ok(result)
}
