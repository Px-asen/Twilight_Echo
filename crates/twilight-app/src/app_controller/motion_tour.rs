//! Measure normal presentation without synchronous draws or readbacks in timed phases.
use super::*;
use gpui::{AppContext as _, AsyncApp, FrameDurationSnapshot, WindowHandle, px, size};
use serde_json::{Value, json};
use std::path::Path;

type MainWindow = WindowHandle<TwilightDesktopApp>;

#[cfg(all(windows, feature = "visual-tests"))]
mod audio;
#[cfg(windows)]
mod cpu;
#[cfg(all(windows, feature = "visual-tests"))]
mod hidden_lyrics;

pub fn run_motion_tour(dir: PathBuf) -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(2);
    let mode = args.next();
    let mode = mode.as_deref().unwrap_or_default();
    let player_glass = if mode == "--glass" {
        Some(true)
    } else if mode == "--plain" {
        Some(false)
    } else {
        None
    };
    anyhow::ensure!(
        (mode.is_empty() || player_glass.is_some() || mode == "--audio" || mode == "--audio-focus" || mode == "--audio-open"
            || mode == "--audio-hint" || mode == "--file-covers" || mode == "--hidden-lyrics")
            && args.next().is_none(),
        "expected <new-directory> [--glass | --plain | --file-covers | --audio | --audio-focus | --audio-open | --audio-hint | --hidden-lyrics]"
    );
    fs::create_dir(&dir)?;
    if mode == "--hidden-lyrics" {
        #[cfg(all(windows, feature = "visual-tests"))]
        return hidden_lyrics::run(dir);
        #[cfg(not(all(windows, feature = "visual-tests")))]
        anyhow::bail!("--hidden-lyrics requires Windows and --features frame-metrics,visual-tests");
    }
    if mode == "--audio" || mode == "--audio-focus" || mode == "--audio-open" || mode == "--audio-hint" {
        #[cfg(all(windows, feature = "visual-tests"))]
        return audio::run(dir, if mode == "--audio-open" {
            audio::Tour::Open
        } else if mode == "--audio-focus" {
            audio::Tour::Focus
        } else if mode == "--audio-hint" {
            audio::Tour::Hint
        } else {
            audio::Tour::Playback
        });
        #[cfg(not(all(windows, feature = "visual-tests")))]
        anyhow::bail!("audio tours require Windows and --features frame-metrics,visual-tests");
    }
    let file_covers = mode == "--file-covers";
    let covers = if file_covers {
        TourCoverAssets::generate_files_in(&dir.join("covers"))?
    } else {
        TourCoverAssets::generate_in(&dir.join("covers"))?
    };
    let report = dir.join("motion.json");
    let destination = report.clone();
    gpui_platform::application().run(move |cx| {
        cx.set_quit_mode(gpui::QuitMode::Explicit);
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
                cx.new(|cx| TwilightDesktopApp::build_session(Some((covers, TourTempGuard(None))), win, cx))
            })
            .expect("motion tour window");
        cx.activate(true);
        cx.spawn(async move |cx| {
            let result = measure(handle, cx, &dir, player_glass).await.and_then(|mut report| {
                report["coverSource"] = json!(if file_covers { "file" } else { "embedded" });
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

async fn measure(handle: MainWindow, cx: &mut AsyncApp, dir: &Path, player_glass: Option<bool>) -> anyhow::Result<Value> {
    handle.update(cx, |app, win, cx| {
        app.apply_tour_scene(TourSceneId::HomeDark, win, cx);
        app.shell.update(cx, |shell, cx| {
            shell.model.playback.is_playing = false;
            if let Some(enabled) = player_glass {
                shell.model.player_bar_materials = None;
                shell.model.liquid_glass_chrome = enabled;
            }
            cx.notify();
        });
        app.sync_home_playback(cx);
        win.activate_window();
        cx.notify();
    })?;
    // Wait for activation before timing the entrance. Never force focus back
    // if a user switches away during a measurement.
    let launched = Instant::now();
    while !handle.update(cx, |_, win, _| win.is_window_active())? {
        anyhow::ensure!(launched.elapsed() < Duration::from_secs(10), "tour not activated");
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
    cx.background_executor().timer(Duration::from_secs(3)).await;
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
        ("home-idle", 4000),
        ("home-scroll", 4000),
        ("home-playing", 4000),
        ("open-player", 1200),
        ("lyrics", 10000),
        ("resize", 2400),
        ("close-player", 1200),
        ("reopen-player", 1200),
        ("return-home", 1200),
    ] {
        if player_glass.is_some() && !matches!(name, "home-idle" | "home-scroll") {
            break;
        }
        let mut journal = matches!(name, "open-player" | "reopen-player" | "close-player" | "resize" | "home-scroll" | "home-playing")
            .then(|| cx.update(|cx| cx.foreground_journal().collector()));
        let (before, initial, mut focused, initial_theme) = handle.update(cx, |app, win, cx| {
            let start = win.frame_duration_snapshot();
            if name == "open-player" {
                app.apply_tour_scene(TourSceneId::PlayingMusicLyrics, win, cx);
                cx.notify();
            } else if matches!(name, "close-player" | "reopen-player" | "return-home") {
                app.set_playing_page_open(name == "reopen-player", cx);
                cx.notify();
            }
            (start, win.viewport_size(), win.is_window_active(),
                twilight_ui::ActiveThemeState::window_theme_generation(win, cx))
        })?;
        #[cfg(all(windows, feature = "visual-tests"))]
        let gpu = gpui::profiler::gpu_samples::start();
        #[cfg(windows)]
        let cpu = cpu::Sample::start(None)?;
        let start = Instant::now();
        let duration = Duration::from_millis(duration_ms);
        let mut min_width = initial.width.as_f32();
        let mut max_width = min_width;
        let mut max_scroll = 0_f64;
        while start.elapsed() < duration {
            cx.background_executor()
                .timer(Duration::from_millis(if name == "home-scroll" { 16 } else { 50 }))
                .await;
            let elapsed = start.elapsed().as_secs_f64();
            if name == "home-scroll" {
                cx.update_window(handle.into(), |_, win, cx| {
                    let dy = if elapsed % 2. < 1. { -22. } else { 22. };
                    win.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position: gpui::point(px(640.), px(400.)),
                        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(dy))),
                        ..Default::default()
                    }), cx);
                })?;
            }
            handle.update(cx, |app, win, cx| {
                focused &= win.is_window_active();
                let width = win.viewport_size().width.as_f32();
                min_width = min_width.min(width);
                max_width = max_width.max(width);
                if name == "home-scroll" {
                    let obs = app.local_pages.read(cx).home_scroll_observation();
                    max_scroll = max_scroll.max(obs["offset"].as_f64().unwrap_or_default().abs());
                }
                if matches!(name, "lyrics" | "resize" | "home-playing") {
                    // Use the production 50 ms transport cadence. GPUI owns animation ticks.
                    let position = if name == "lyrics" { 9.5 } else { 19.5 } + elapsed;
                    if name != "home-playing" {
                        app.playing_music.update(cx, |page, cx| {
                            page.model.position_sec = position;
                            page.model.is_playing = true;
                            cx.notify();
                        });
                    }
                    app.shell.update(cx, |shell, cx| {
                        shell.model.playback.position_sec = position;
                        shell.model.playback.is_playing = true;
                        cx.notify();
                    });
                    app.sync_home_playback(cx);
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
        let (after, final_theme) = handle.update(cx, |_, win, cx| {
            (win.frame_duration_snapshot(), twilight_ui::ActiveThemeState::window_theme_generation(win, cx))
        })?;
        let mut phase = phase_delta(before, after)?;
        #[cfg(windows)]
        {
            phase["cpu"] = cpu.finish()?;
        }
        #[cfg(all(windows, feature = "visual-tests"))]
        {
            phase["gpuMs"] = gpu_distribution(gpu.take());
            drop(gpu);
        }
        phase["name"] = json!(name);
        phase["elapsedMs"] = json!(start.elapsed().as_millis());
        phase["initialViewport"] = json!([initial.width.as_f32(), initial.height.as_f32()]);
        phase["widthRange"] = json!([min_width, max_width]);
        phase["focused"] = json!(focused);
        if let Some(journal) = journal.as_mut() {
            let entries = journal.collect_unseen();
            phase["submissionTiming"] = submission_timing(&entries, handle.into());
            if matches!(name, "home-scroll" | "home-playing" | "resize") {
                phase["drawGroups"] = draw_groups(&entries, handle.into());
            }
            phase["slowestDraw"] = slowest_draw(entries, handle.into());
        }
        if name == "home-scroll" {
            phase["scrollPx"] = json!(max_scroll);
        }
        if name == "resize" {
            // This fixture uses the built-in theme without authored media queries.
            phase["themeStable"] = json!(initial_theme.is_some() && initial_theme == final_theme);
        }
        phase["complete"] = json!(
            focused
                && match name {
                    "home-idle" => idle_frames(&phase),
                    "home-scroll" => max_scroll > 100.,
                    "home-playing" => phase["presents"].as_u64().unwrap_or(0) >= 2,
                    _ => phase["presentMs"]["samples"].as_u64().unwrap_or(0) >= 2,
                }
                && (name != "resize" || (max_width - min_width > 32. && phase["themeStable"] == true))
        );
        phases.push(phase);
    }
    report["complete"] = json!(phases.iter().all(|p| p["complete"] == true));
    report["phases"] = Value::Array(phases);
    if let Some(enabled) = player_glass {
        let matched = handle.update(cx, |app, _, cx| {
            let model = &app.shell.read(cx).model;
            model.window.has_player_bar && model.player_bar_mode == PlayerBarMode::Standard
                && model.player_bar_materials.is_none() && model.liquid_glass_chrome == enabled
        })?;
        anyhow::ensure!(matched, "standard player material changed during sampling");
        report["playerGlass"] = json!(enabled);
        return Ok(report);
    }
    #[cfg(target_os = "windows")]
    {
        report["windows"] = check_windows(handle, cx, dir).await?;
    }
    Ok(report)
}

// Keep native paints without a frame signal separate: their draw and
// submission are timed, but the beginning of main-thread work is unknown.
fn submission_timing(
    drained: &gpui::profiler::journal::DrainedEntries,
    main: gpui::AnyWindowHandle,
) -> Value {
    use gpui::profiler::journal::{ForegroundJournalEntry::Boundary, IntervalBoundary::Presented};
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let mut count = 0;
    let mut no_signal = 0;
    let mut missed = 0;
    let mut worst = [None, None];
    for entry in &drained.entries {
        let Boundary(Presented(p)) = entry else { continue };
        let f = &p.frame;
        if f.window_id != main.window_id() { continue }
        count += 1;
        let submit = p.presentation.present_start;
        let work = f.work(submit);
        let bucket = usize::from(work.is_none());
        no_signal += bucket;
        missed += f.missed_refreshes(submit).unwrap_or(0);
        let duration = work.unwrap_or_else(|| submit.saturating_duration_since(f.draw_start));
        if worst[bucket].as_ref().is_none_or(|(max, _)| duration > *max) {
            worst[bucket] = Some((duration, json!({
                "submission":count,
                "workMs":work.map(ms),
                "beforeDrawMs":f.work_start().map(|t| ms(f.draw_start.saturating_duration_since(t))),
                "drawMs":ms(f.draw_duration()),
                "afterDrawMs":ms(submit.saturating_duration_since(f.draw_end)),
                "presentMs":ms(p.presentation.present_duration()),
                "missedRefreshes":f.missed_refreshes(submit),
            })));
        }
    }
    let [signaled, native] = worst;
    json!({
        "lostEntries":drained.lost, "frames":count, "withoutSignal":no_signal,
        "missedRefreshes":missed, "longestWork":signaled.map(|(_, frame)| frame),
        "longestUnsignaledDrawToSubmit":native.map(|(_, frame)| frame),
    })
}

// Compare the views present in the slow tail with the rest of the same
// phase. The journal only reports views above its recording threshold.
fn draw_groups(
    drained: &gpui::profiler::journal::DrainedEntries,
    main: gpui::AnyWindowHandle,
) -> Value {
    use gpui::profiler::journal::{ForegroundEvent as Event, ForegroundJournalEntry::Event as Recorded};
    let mut draws = drained.entries.iter().filter_map(|entry| match entry {
        Recorded(Event::Draw(d)) if d.window_id == main.window_id() => Some(d),
        _ => None,
    }).collect::<Vec<_>>();
    if draws.is_empty() || drained.lost != 0 {
        return Value::Null;
    }
    let mut times = draws.iter().map(|d| d.draw_end - d.draw_start).collect::<Vec<_>>();
    times.sort_unstable();
    let cutoff = times[times.len() * 95 / 100];
    draws.sort_unstable_by_key(|d| d.draw_start);
    let mut totals = [std::collections::BTreeMap::new(), std::collections::BTreeMap::new()];
    for entry in &drained.entries {
        let Recorded(Event::View(v)) = entry else { continue };
        let index = draws.partition_point(|d| d.draw_start <= v.start);
        let Some(d) = draws[..index].last() else { continue };
        if v.end > d.draw_end { continue }
        let group = usize::from(d.draw_end - d.draw_start >= cutoff);
        let key = format!("{}:{}", v.name, v.phase.as_str());
        let (n, ms) = totals[group].entry(key).or_insert((0usize, 0.0));
        *n += 1;
        *ms += v.self_duration.as_secs_f64() * 1000.;
    }
    let slow = times.len() - times.partition_point(|t| *t < cutoff);
    json!({"cutoffMs":cutoff.as_secs_f64()*1000., "views":"[events, summed exclusive ms]",
           "below":{"draws":draws.len()-slow,"views":totals[0]},
           "tail":{"draws":slow,"views":totals[1]}})
}

// Percentiles for a short transition can describe different frames in each
// phase. Keep the worst draw's phases and exclusive view timings together.
fn slowest_draw(
    drained: gpui::profiler::journal::DrainedEntries,
    main: gpui::AnyWindowHandle,
) -> Value {
    use gpui::profiler::journal::{ForegroundEvent as Event, ForegroundJournalEntry::Event as Recorded};
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let draws = drained.entries.iter().filter_map(|entry| match entry {
        Recorded(Event::Draw(draw)) if draw.window_id == main.window_id() => Some(draw),
        _ => None,
    });
    let mut recorded = 0;
    let Some((index, draw)) = draws.inspect(|_| recorded += 1)
        .enumerate().max_by_key(|(_, d)| d.draw_end - d.draw_start) else {
        return Value::Null;
    };
    let views = drained.entries.iter().filter_map(|entry| match entry {
        Recorded(Event::View(v)) if v.start >= draw.draw_start && v.end <= draw.draw_end => {
            Some(json!({"view": v.name, "phase": v.phase.as_str(), "selfMs": ms(v.self_duration)}))
        }
        _ => None,
    }).collect::<Vec<_>>();
    json!({
        "ordinal": index + 1, "recordedDraws": recorded, "lostEntries": drained.lost,
        "drawMs": ms(draw.draw_end - draw.draw_start),
        "requestLayoutMs": ms(draw.phases.request_layout),
        "layoutAndPrepaintMs": ms(draw.phases.prepaint), "paintMs": ms(draw.phases.paint),
        "views": views,
    })
}

#[cfg(target_os = "windows")]
fn open_companion(cx: &mut AsyncApp) -> anyhow::Result<WindowHandle<gpui::Empty>> {
    cx.update(|cx| {
        cx.open_window_sync(gpui::WindowOptions {
            focus: false,
            window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::centered(
                None, size(px(300.), px(180.)), cx,
            ))),
            ..Default::default()
        }, |_, cx| cx.new(|_| gpui::Empty))
    })
}

#[cfg(target_os = "windows")]
async fn check_windows(main: MainWindow, cx: &mut AsyncApp, dir: &Path) -> anyhow::Result<Value> {
    // Keep an independent static companion alive while the main window animates.
    let companion = open_companion(cx)?;
    let settle = Duration::from_millis(500);
    cx.background_executor().timer(settle).await;
    let start = companion.update(cx, |_, w, _| w.frame_duration_snapshot())?;
    cx.background_executor().timer(settle).await;
    let callbacks = companion.update(cx, |_, w, _| {
        w.frame_duration_snapshot().frame_callbacks - start.frame_callbacks
    })?;
    anyhow::ensure!(callbacks < 3, "idle companion received {callbacks} callbacks");
    main.update(cx, |app, w, cx| {
        // End the simulated stream before measuring a restore with no animation.
        app.shell.update(cx, |shell, cx| {
            shell.model.playback.is_playing = false;
            cx.notify();
        });
        app.sync_home_playback(cx);
        w.minimize_window();
    })?;
    cx.background_executor().timer(settle).await;
    anyhow::ensure!(!main.update(cx, |_, w, _| w.is_visible())?, "not minimized");
    anyhow::ensure!(!cx.update(|cx| cx.suspend_gpu_session()), "suspended live windows");
    companion.update(cx, |_, w, _| w.remove_window())?;
    cx.background_executor().timer(settle).await;
    let before = main.update(cx, |_, w, _| {
        w.refresh();
        w.activate_window();
        w.frame_duration_snapshot().presents
    })?;
    cx.background_executor().timer(settle).await;
    let restored = main.update(cx, |_, w, _| {
        w.is_visible() && w.frame_duration_snapshot().presents > before
    })?;
    anyhow::ensure!(restored, "no frame on restore");
    main.update(cx, |_, w, _| w.render_to_image())??.save(dir.join("restored.png"))?;
    main.update(cx, |_, w, _| w.remove_window())?;
    cx.background_executor().timer(settle).await;
    anyhow::ensure!(cx.update(|cx| cx.suspend_gpu_session()), "GPU suspend refused");
    let reopened = open_companion(cx)?;
    cx.background_executor().timer(settle).await;
    let resumed = reopened.update(cx, |_, w, _| w.frame_duration_snapshot().presents > 0)?;
    anyhow::ensure!(resumed, "no first frame after GPU suspend");
    Ok(json!({"idleCompanionCallbacks":callbacks,"restored":restored,"resumed":resumed}))
}

fn idle_frames(phase: &Value) -> bool {
    phase["callbacks"].as_u64().is_some_and(|n| n < 3)
        && phase["presents"].as_u64().is_some_and(|n| n < 3)
}

#[cfg(all(windows, feature = "visual-tests"))]
fn gpu_distribution(mut times: Vec<std::time::Duration>) -> Value {
    times.sort_unstable();
    let ms = |p: usize| {
        times.get(times.len() * p / 100).map(|t| t.as_secs_f64() * 1000.)
    };
    json!({"samples":times.len(), "p50":ms(50), "p95":ms(95), "p99":ms(99)})
}

fn phase_delta(
    before: FrameDurationSnapshot,
    mut after: FrameDurationSnapshot,
) -> anyhow::Result<Value> {
    let mut result = json!({});
    result["callbacks"] = json!(after.frame_callbacks - before.frame_callbacks);
    result["presents"] = json!(after.presents - before.presents);
    result["layoutPasses"] = json!(after.layout_passes - before.layout_passes);
    let stages = ["requestLayoutMs", "rootLayoutMs", "prepaintMs", "paintMs"];
    for (key, old, new) in [
        (
            "dirtyToPresentMs",
            before.dirty_to_present_histogram,
            &mut after.dirty_to_present_histogram,
        ),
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
    ].into_iter().chain(
        stages.into_iter().zip(before.phase_histograms).zip(&mut after.phase_histograms)
            .map(|((key, old), new)| (key, old, new)),
    ) {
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
