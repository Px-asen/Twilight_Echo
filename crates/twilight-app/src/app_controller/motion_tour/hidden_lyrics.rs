//! Isolated CPU draw costs and actual prepainted rows. No desktop session, transport or present.
use super::*;
use gpui::{Window, WindowBounds, WindowKind, WindowOptions};
use twilight_pages::playing_music::{PlayingMusicActions, PlayingMusicView, PlayingMusicViewModel};
use twilight_ui::audit::NativeUiAudit;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindowVisible};

type Page = WindowHandle<PlayingMusicView>;

fn check_hidden(w: &Window) -> anyhow::Result<()> {
    let hwnd = crate::capture::extract_window_hwnd(w)
        .ok_or_else(|| anyhow::anyhow!("missing lyric HWND"))?;
    anyhow::ensure!(
        unsafe { !IsWindowVisible(hwnd).as_bool() && GetForegroundWindow() != hwnd },
        "lyric fixture must stay hidden"
    );
    Ok(())
}

pub(super) fn run(dir: PathBuf) -> anyhow::Result<()> {
    let report = dir.join("hidden-lyrics.json");
    gpui_platform::application().run(move |cx| {
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).expect("packaged fonts");
        twilight_ui::ActiveThemeState::init_global(cx);
        let options = WindowOptions {
            show: false,
            focus: false,
            // A hidden popup gets its requested client bounds immediately on Windows.
            kind: WindowKind::PopUp,
            window_bounds: Some(WindowBounds::Windowed(gpui::Bounds::centered(
                None,
                size(px(1280.), px(820.)),
                cx,
            ))),
            ..Default::default()
        };
        let page = cx
            .open_window_sync(options, |_, cx| {
                cx.new(|_| {
                    let mut page = PlayingMusicView::new(
                        PlayingMusicViewModel {
                            track_title: "Lyrics".into(),
                            duration_sec: 184.,
                            is_playing: true,
                            ..Default::default()
                        },
                        PlayingMusicActions::default(),
                    );
                    page.stage.backdrop = twilight_core::NowPlayingBackground::Solid;
                    page
                })
            })
            .expect("hidden lyric fixture");
        cx.spawn(async move |cx| {
            if let Err(error) = measure_page(page, &dir, cx).await {
                eprintln!("hidden lyrics: {error:#}");
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    anyhow::ensure!(report.is_file(), "hidden lyric measurement failed");
    println!("{}", report.display());
    Ok(())
}

fn draw(page: Page, cx: &mut AsyncApp) -> anyhow::Result<f64> {
    cx.update_window(page.into(), |_, w, cx| {
        check_hidden(w)?;
        w.refresh();
        let start = Instant::now();
        w.draw(cx).clear(cx);
        Ok(start.elapsed().as_secs_f64() * 1000.)
    })?
}

async fn measure_page(page: Page, dir: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let initial = page.update(cx, |page, _, _| page.model.clone())?;
    let mut phases: Vec<Value> = Vec::new();
    let mut resize = Vec::new();
    // The UI audit serializes styles per row. Replay the same inputs outside timing.
    for audit in [false, true] {
        if audit {
            cx.update(|cx| cx.set_global(NativeUiAudit::default()));
        }
        let mut model = initial.clone();
        model.lines = audio::lyrics(true);
        for (index, (name, anchor)) in [("open", 0), ("seek", 85), ("wrap", 85), ("end", 91)]
            .into_iter()
            .enumerate()
        {
            if name == "wrap" {
                model.appearance.lyrics_max_width = 420.;
                for line in &mut model.lines {
                    line.translation = Some(line.text.repeat(3));
                }
            }
            model.position_sec = anchor as f64 * 2. + 0.25;
            page.update(cx, |page, _, cx| {
                page.update_model(model.clone(), true);
                cx.notify();
            })?;
            let mut frames = Vec::new();
            let mut stages = Vec::new();
            let mut journal = cx.update(|cx| cx.foreground_journal().collector());
            for frame in 0..5 {
                if !audit {
                    frames.push(json!(draw(page, cx)?));
                    stages.push(slowest_draw(journal.collect_unseen(), page.into()));
                    continue;
                }
                cx.update(|cx| cx.global_mut::<NativeUiAudit>().elements.clear());
                draw(page, cx)?;
                frames.push(cx.update(|cx| {
                    let marks = &cx.global::<NativeUiAudit>().elements;
                    let visible: Vec<_> = marks
                        .keys()
                        .filter_map(|key| key.strip_prefix("pm-lrc-row-")?.parse::<usize>().ok())
                        .collect();
                    anyhow::ensure!(visible.contains(&anchor), "{name}: missing row {anchor}");
                    let measured = marks
                        .keys()
                        .filter(|k| k.starts_with("pm-lrc-measure-"))
                        .count();
                    anyhow::ensure!(
                        measured + visible.len() < model.lines.len(),
                        "{name}: measured the whole song"
                    );
                    if frame == 4 {
                        anyhow::ensure!(measured == 0, "{name}: measurements did not settle");
                        check_spacing(marks, model.lines.len())?;
                    }
                    Ok::<_, anyhow::Error>(json!({
                        "visible":visible, "measurementRows":measured,
                        "anchorBounds":marks[&format!("pm-lrc-row-{anchor}")],
                    }))
                })?);
            }
            if audit {
                phases[index]["audit"] = json!(frames);
                snapshot(page, dir, name, cx)?;
            } else {
                phases.push(json!({"name":name, "cpuMs":frames, "stages":stages}));
            }
        }
        if !audit {
            resize = resize_pass(page, cx)?;
            if let Some(seconds) = std::env::var_os("TWILIGHT_LYRIC_SOAK_SECONDS") {
                soak(page, cx, dir, seconds.to_string_lossy().parse()?).await?;
            }
        }
    }
    // Send input only to this GPUI window, never to the OS input queue.
    cx.update_window(page.into(), |_, w, cx| {
        check_hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(px(950.), px(330.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(2900.))),
                ..Default::default()
            }),
            cx,
        );
        check_hidden(w)
    })??;
    let start = Instant::now();
    loop {
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
        cx.update(|cx| cx.global_mut::<NativeUiAudit>().elements.clear());
        draw(page, cx)?;
        let arrived = page.update(cx, |page, _, _| {
            page.controller.springs_pos_y.iter().all(|s| s.arrived())
        })?;
        if arrived {
            break;
        }
        anyhow::ensure!(
            start.elapsed() < Duration::from_secs(4),
            "browse did not settle"
        );
    }
    snapshot(page, dir, "browse", cx)?;
    let browse = page.update(cx, |page, _, cx| {
        let state = page.lyric_viewport_observation();
        let marks = &cx.global::<NativeUiAudit>().elements;
        check_spacing(marks, page.model.lines.len())?;
        let rows: Vec<_> = (0..page.model.lines.len())
            .filter_map(|i| {
                marks
                    .get(&format!("pm-lrc-row-{i}"))
                    .map(|v| json!([i, v[0]]))
            })
            .collect();
        Ok::<_, anyhow::Error>(
            json!({"browsing":state["browsing"], "offset":state["offset"], "rows":rows}),
        )
    })??;
    anyhow::ensure!(
        browse["browsing"] == true,
        "wheel did not reach the lyric list"
    );
    let report = json!({"measurement":"hidden synchronous CPU draw + clear (ms), no present; audit replayed separately",
                        "phases":phases, "browse":browse, "resize":resize});
    fs::write(
        dir.join("hidden-lyrics.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(())
}

fn resize_pass(page: Page, cx: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    use windows::Win32::UI::WindowsAndMessaging::{
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos,
    };
    let (hwnd, scale, size) = page.update(cx, |_, w, _| {
        check_hidden(w)?;
        Ok::<_, anyhow::Error>((
            crate::capture::extract_window_hwnd(w).unwrap(),
            w.scale_factor(),
            w.viewport_size(),
        ))
    })??;
    let mut result = Vec::new();
    let mut journal = cx.update(|cx| cx.foreground_journal().collector());
    for i in (1..=24).chain((0..24).rev()) {
        let width = (size.width.as_f32() - i as f32 * 10.) * scale;
        // WM_SIZE re-enters GPUI. Never hold a window borrow here, and keep
        // the hidden popup in place without activation or a z-order change.
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                width.round() as i32,
                (size.height.as_f32() * scale).round() as i32,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
            )?;
        }
        let actual = page.update(cx, |_, w, _| w.viewport_size().width.as_f32())?;
        anyhow::ensure!(
            (actual * scale - width).abs() <= 1.,
            "resize mismatch: {actual} vs {}",
            width / scale
        );
        let cpu = draw(page, cx)?;
        result.push(json!({"width":actual,"cpuMs":cpu,"stages":slowest_draw(journal.collect_unseen(),page.into())}));
    }
    Ok(result)
}

// Drive the page with a synthetic clock, without a transport or an audio device.
async fn soak(page: Page, cx: &mut AsyncApp, dir: &Path, seconds: u64) -> anyhow::Result<()> {
    let start = Instant::now();
    let mut draws = 0;
    let mut worst = 0_f64;
    let mut samples = Vec::new();
    fs::write(dir.join("soak.pid"), std::process::id().to_string())?;
    while start.elapsed().as_secs() < seconds {
        let position = start.elapsed().as_secs_f64() % 184.;
        page.update(cx, |page, _, cx| {
            page.model.position_sec = position;
            cx.notify();
        })?;
        worst = worst.max(draw(page, cx)?);
        draws += 1;
        if start.elapsed().as_secs() >= samples.len() as u64 * 10 {
            let anchor = page.update(cx, |page, _, _| page.controller.playhead.scroll_to_index)?;
            anyhow::ensure!(
                anchor == (position / 2.) as usize,
                "clock diverged: {anchor} at {position}"
            );
            samples.push(
                json!({"elapsed":start.elapsed().as_secs_f64(),"draws":draws,
                                "anchor":anchor,"peakCpuMs":worst}),
            );
            worst = 0.;
        }
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
    fs::write(
        dir.join("soak.json"),
        serde_json::to_vec_pretty(&json!({
            "seconds":start.elapsed().as_secs_f64(),"draws":draws,"samples":samples
        }))?,
    )?;
    Ok(())
}

fn check_spacing(
    marks: &std::collections::BTreeMap<String, Vec<[f32; 4]>>,
    len: usize,
) -> anyhow::Result<()> {
    let mut previous = None;
    for i in 0..len {
        if let Some(bounds) = marks.get(&format!("pm-lrc-row-{i}")) {
            let [_, y, _, height] = bounds[0];
            if let Some((j, bottom)) = previous {
                anyhow::ensure!(
                    j + 1 == i && y >= bottom,
                    "gap in indices or overlap at row {i}"
                );
            }
            previous = Some((i, y + height));
        }
    }
    anyhow::ensure!(previous.is_some(), "no lyrics in view");
    Ok(())
}

fn snapshot(page: Page, dir: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(page.into(), |_, w, _| {
        check_hidden(w)?;
        w.render_to_image()?.save(dir.join(format!("{name}.png")))?;
        check_hidden(w)
    })?
}
