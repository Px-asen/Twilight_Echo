//! Playback benchmarks. The native decoder feeds a paced, isolated
//! bridge sink; only the PCM destination and the desktop session host tick
//! are replaced. GPUI and the application's live-state ticker run normally.
use super::*;
use std::{
    io::{Seek, SeekFrom, Write},
    os::windows::io::{AsHandle, OwnedHandle},
    sync::atomic::{AtomicU64, Ordering},
};
use twilight_core::NowPlayingBackground::{Fluid, Solid};
use twilight_pages::playing_music::{LyricLineModel, LyricWordItem};

mod focus;

struct Bridge {
    frames: Arc<AtomicU64>,
    driver: OwnedHandle,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tour {
    Playback,
    Focus,
    Open,
    Hint,
}

pub(super) fn run(dir: PathBuf, tour: Tour) -> anyhow::Result<()> {
    let soak = if tour == Tour::Playback {
        std::env::var("TWILIGHT_GPUI_SOAK_SECONDS").map_or(Ok(0), |s| s.parse::<u32>())?
    } else {
        0
    };
    anyhow::ensure!(soak <= 3600, "TWILIGHT_GPUI_SOAK_SECONDS cannot exceed 3600");
    // Resume follows a seek to 6s, the combined pass and two warmups.
    let track_secs = (soak + 32).max(183);
    let profile = tempfile::tempdir_in(dir.canonicalize()?)?;
    anyhow::ensure!(std::env::var_os("TWILIGHT_GPUI_STREAMING_FIXTURE_DIR").is_none());
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.path());
        std::env::set_var("TWILIGHT_GPUI_HOME_SIGNAL", "1");
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = super::super::builtins_probe::init_with_duration(
        profile.path(), ThemeMode::Dark, false, &io, Some(track_secs), |_| Ok(()),
    )?;
    // a1: 48 kHz stereo, 16 bit. Keep the database, WAV header and PCM in sync.
    let mut wav = fs::OpenOptions::new()
        .write(true)
        .open(profile.path().join("music/a1.wav"))?;
    let mut pcm = Vec::with_capacity(48000 * 4);
    for i in 0..48000 {
        let t = std::f32::consts::TAU * i as f32 / 48000.;
        let env = 0.6 + 0.35 * (2. * t).sin();
        for f in [950., 1450.] {
            let sweep = (180. + f * i as f32 / 48000.) * t;
            let sample = (env * (8000. * (90. * t).sin() + 9000. * sweep.sin())) as i16;
            pcm.extend_from_slice(&sample.to_le_bytes());
        }
    }
    wav.seek(SeekFrom::Start(44))?;
    anyhow::ensure!(wav.metadata()?.len() == 44 + u64::from(track_secs) * pcm.len() as u64);
    for _ in 0..track_secs {
        wav.write_all(&pcm)?;
    }
    drop(wav);
    let pb = rt.app().playback();
    pb.set_volume(0.7)?;
    pb.play()?;
    let report = dir.join("motion.json");
    let sink = report.clone();
    let frames = Arc::new(AtomicU64::new(0));
    let read = frames.clone();
    let (stop, shutdown) = std::sync::mpsc::channel();
    let player = rt.clone();
    let thread = std::thread::spawn(move || -> anyhow::Result<()> {
        let pb = player.app().playback();
        let engine = pb.native().unwrap().engine.clone();
        anyhow::ensure!(engine.playback_info()?.output_info.actual_backend == "bridge-pcm");
        let mut next = Instant::now();
        let mut tick = next;
        loop {
            if let Some(block) = engine.pull_bridge_pcm_timeline(480, 2, 16384)?
                && block.pcm_samples.iter().any(|s| s.abs() > 0.0001)
            {
                read.fetch_add(block.pcm_info.frames as u64, Ordering::Relaxed);
            }
            if Instant::now() >= tick {
                pb.tick_shared(now_epoch_ms())?;
                tick += Duration::from_millis(50);
            }
            next += Duration::from_millis(10);
            if shutdown
                .recv_timeout(next.saturating_duration_since(Instant::now()))
                .is_ok()
            {
                break;
            }
        }
        Ok(())
    });
    let bridge = Bridge {
        frames,
        driver: thread.as_handle().try_clone_to_owned()?,
    };
    let runtime = rt.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        SessionContext::new(Some(runtime.clone()), None, Default::default()).publish(cx);
        let mut options = main_window_options(cx);
        options.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::centered(
            None,
            size(px(1280.), px(820.)),
            cx,
        )));
        let h = cx
            .open_window_sync(options, |w, cx| {
                cx.new(|cx| TwilightDesktopApp::new(None, w, cx))
            })
            .unwrap();
        cx.activate(true);
        cx.spawn(async move |cx| {
            if let Err(e) = measure_audio(h, &runtime, &bridge, &sink, tour, soak, track_secs, cx).await {
                eprintln!("audio tour: {e:#}");
                let mut data: Value = fs::read(&sink)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_else(|| json!({}));
                data["complete"] = json!(false);
                data["error"] = json!(format!("{e:#}"));
                let _ = fs::write(&sink, data.to_string());
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let _ = stop.send(());
    thread.join().expect("PCM thread panicked")?;
    pb.pause()?;
    let result: Value = serde_json::from_slice(&fs::read(&report)?)?;
    println!("{}", report.display());
    anyhow::ensure!(result["complete"] == true, "incomplete playback samples");
    Ok(())
}

pub(super) fn lyrics(words: bool) -> Vec<LyricLineModel> {
    timed_lyrics(words, 92)
}

fn timed_lyrics(words: bool, count: usize) -> Vec<LyricLineModel> {
    let lines = [
        "晨光落在旧车站的玻璃窗上",
        "远处的列车绕过蓝色山岗",
        "你把风声写进未寄出的信",
        "天亮之前我们再听一遍",
    ];
    (0..count)
        .map(|i| {
            let text = lines[i % lines.len()];
            let start = i as f64 * 2.;
            let step = 2. / text.chars().count() as f64;
            LyricLineModel {
                row_key: format!("line-{i}"),
                text: text.into(),
                start_sec: Some(start),
                end_sec: Some(start + 2.),
                timed: true,
                words: if words {
                    text.chars()
                        .enumerate()
                        .map(|(j, c)| LyricWordItem {
                            text: c.to_string(),
                            start_sec: start + j as f64 * step,
                            end_sec: start + (j + 1) as f64 * step,
                        })
                        .collect()
                } else {
                    Vec::new()
                },
                ..Default::default()
            }
        })
        .collect()
}

// Exercise the normal event queue after idle without explicitly requesting a frame.
async fn switch_player(h: MainWindow, open: bool, cx: &mut AsyncApp) -> anyhow::Result<f64> {
    let start = Instant::now();
    let before = h.update(cx, |app, w, cx| {
        let shell = &app.shell.read(cx).model;
        anyhow::ensure!(shell.active_page_id == "local-home" && shell.window.immersive != open);
        let action = if open {
            ShellAction::OpenPlayingPage
        } else {
            ShellAction::ExitPlayingPage
        };
        push_event(&app.event_queue, AppEvent::Shell(action));
        Ok(w.frame_duration_snapshot().presents)
    })??;
    loop {
        cx.background_executor()
            .timer(Duration::from_millis(5))
            .await;
        let ready = h.update(cx, |app, w, cx| {
            app.shell.read(cx).model.window.immersive == open
                && w.frame_duration_snapshot().presents > before
        })?;
        anyhow::ensure!(
            start.elapsed() < Duration::from_secs(1),
            "no frame on page switch"
        );
        if ready {
            return Ok(start.elapsed().as_secs_f64() * 1000.);
        }
    }
}

fn configure_scene(
    h: MainWindow,
    cx: &mut AsyncApp,
    words: bool,
    fluid: bool,
    bars: bool,
    reactive: bool,
    line_count: usize,
) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.shell.update(cx, |sh, cx| {
            sh.model.player_bar_mode = PlayerBarMode::Compact;
            sh.model.compact_visualizer_enabled = bars;
            cx.notify();
        });
        app.playing_music.update(cx, |page, cx| {
            page.stage.backdrop = if fluid { Fluid } else { Solid };
            page.stage.full_motion = true;
            page.stage.fluid.audio_reactive = reactive;
            let mut m = page.model.clone();
            m.lines = timed_lyrics(words, line_count);
            m.appearance.karaoke_enabled = true;
            page.update_model(m, true);
            cx.notify();
        });
        cx.notify();
    })
}

async fn measure_open(
    h: MainWindow,
    frames: &AtomicU64,
    mut report: Value,
    path: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    report["mode"] = json!("audio-open");
    // Prepare the same timed lyrics before either opening, without ever
    // mounting the player or loading a second tour scene into the shell.
    configure_scene(h, cx, true, true, true, true, 92)?;
    cx.background_executor().timer(Duration::from_secs(1)).await;
    let mut phases = Vec::new();
    for (name, open) in [("open-player", true), ("close-player", false), ("reopen-player", true)] {
        use gpui::profiler::journal::{ForegroundEvent, ForegroundJournalEntry, IntervalBoundary};
        let mut journal = cx.update(|cx| cx.foreground_journal().collector());
        let (before, mut focused) = h.update(cx, |_, w, _| {
            (w.frame_duration_snapshot(), w.is_window_active())
        })?;
        let base = frames.load(Ordering::Relaxed);
        let start = Instant::now();
        let requested = cx.background_executor().now();
        switch_player(h, open, cx).await?;
        while start.elapsed() < Duration::from_millis(1200) {
            cx.background_executor().timer(Duration::from_millis(50)).await;
            focused &= h.update(cx, |_, w, _| w.is_window_active())?;
        }
        let elapsed = start.elapsed().as_secs_f64();
        let decoded = (frames.load(Ordering::Relaxed) - base) as f64 / 48000.;
        let (after, on_page, playing, lines, words) = h.update(cx, |app, w, cx| {
            let shell = &app.shell.read(cx).model;
            let player = &app.playing_music.read(cx).model;
            (w.frame_duration_snapshot(),
             shell.active_page_id == "local-home" && shell.window.immersive == open,
             shell.playback.is_playing, player.lines.len(),
             player.lines.first().map_or(0, |l| l.words.len()))
        })?;
        let mut phase = phase_delta(before, after)?;
        phase["name"] = json!(name);
        phase["focused"] = json!(focused);
        phase["playback"] = json!({"elapsed":elapsed, "nonSilentSec":decoded,
            "onPage":on_page, "playing":playing, "lines":lines, "words":words});
        // A playback frame may already be queued when the action arrives.
        // Require evidence of the destination view in the submitted scene.
        let entries = journal.collect_unseen();
        let target = if open { "::PlayingMusicView" } else { "::LocalPagesView" };
        let mut ordinal = 0;
        let mut target_interval = None;
        for entry in &entries.entries {
            match entry {
                ForegroundJournalEntry::Event(ForegroundEvent::View(view))
                    if view.name.ends_with(target) && view.start >= requested => {
                        target_interval = Some((view.start, view.end));
                    }
                ForegroundJournalEntry::Boundary(IntervalBoundary::Presented(p))
                    if p.frame.window_id == h.window_id() => {
                        ordinal += 1;
                        if target_interval.is_some_and(|(start, end)| {
                            start >= p.frame.draw_start && end <= p.frame.draw_end
                        }) {
                            phase["firstTarget"] = json!({
                                "submission":ordinal,
                                "waitMs":(p.frame.draw_start-requested).as_secs_f64()*1000.,
                                "drawMs":(p.frame.draw_end-p.frame.draw_start).as_secs_f64()*1000.,
                                "toSubmitMs":(p.presentation.present_end-requested).as_secs_f64()*1000.,
                            });
                            break;
                        }
                    }
                _ => {}
            }
        }
        phase["slowestDraw"] = slowest_draw(entries, h.into());
        phase["complete"] = json!(focused && on_page && playing && lines == 92 && words > 0
            && phase["firstTarget"].is_object()
            && (elapsed - decoded).abs() < 0.2 && phase["presents"].as_u64().unwrap_or(0) >= 2
            && phase["slowestDraw"]["lostEntries"] == 0
            && phase["slowestDraw"]["recordedDraws"] == phase["drawMs"]["samples"]);
        phases.push(phase);
        h.update(cx, |_, w, _| w.render_to_image())??
            .save(path.with_file_name(format!("{name}.png")))?;
    }
    report["complete"] = json!(phases.iter().all(|phase| phase["complete"] == true));
    report["phases"] = json!(phases);
    fs::write(path, serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}

// Observe the last submitted scene. Forcing a redraw here would hide a missing wakeup.
async fn measure_hint(
    h: MainWindow,
    mut report: Value,
    path: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    report["mode"] = json!("audio-hint");
    cx.background_executor().timer(Duration::from_secs(1)).await;
    switch_player(h, true, cx).await?;
    configure_scene(h, cx, true, false, false, false, 92)?;
    // Keep the opening transition as a separate control: it can animate even
    // without the intro. Start the real delay on an already quiet player.
    h.update(cx, |app, _, cx| {
        app.playing_music.update(cx, |player, cx| {
            anyhow::ensure!(player.lyric_hint.pending, "expected a new profile");
            player.lyric_hint.pending = false;
            cx.notify();
            Ok::<_, anyhow::Error>(())
        })
    })??;
    cx.background_executor().timer(Duration::from_millis(750)).await;
    let opening = h.update(cx, |_, w, _| {
        anyhow::ensure!(w.is_window_active(), "opening control lost focus");
        Ok::<_, anyhow::Error>(w.frame_duration_snapshot())
    })??;
    cx.background_executor().timer(Duration::from_millis(450)).await;
    let after = h.update(cx, |app, w, cx| {
        anyhow::ensure!(w.is_window_active(), "opening control lost focus");
        anyhow::ensure!(!app.playing_music.read(cx).lyric_hint.pending, "intro enabled during control");
        Ok::<_, anyhow::Error>(w.frame_duration_snapshot())
    })??;
    report["openingWithoutHint"] = phase_delta(opening, after)?;
    cx.background_executor().timer(Duration::from_secs(5)).await;
    let before = h.update(cx, |_, w, _| {
        anyhow::ensure!(w.is_window_active(), "idle control lost focus");
        Ok::<_, anyhow::Error>(w.frame_duration_snapshot())
    })??;
    cx.background_executor().timer(Duration::from_secs(1)).await;
    let after = h.update(cx, |app, w, cx| {
        anyhow::ensure!(w.is_window_active(), "idle control lost focus");
        app.playing_music.update(cx, |player, cx| {
            player.lyric_hint.pending = true;
            cx.notify();
        });
        Ok::<_, anyhow::Error>(w.frame_duration_snapshot())
    })??;
    let start = Instant::now();
    report["beforeHint"] = phase_delta(before, after)?;
    let mut phases = Vec::new();
    let mut focused = true;
    let mut paused = true;
    let mut on_page = true;
    for (name, from_ms, until_ms, visible, idle) in [
        ("waiting", 750, 1200, false, true),
        ("pulses", 1300, 4300, true, false),
        ("holding", 5000, 18800, true, true),
        ("expired", 20700, 22200, false, true),
    ] {
        cx.background_executor()
            .timer(Duration::from_millis(from_ms).saturating_sub(start.elapsed()))
            .await;
        let before = h.update(cx, |_, w, _| w.frame_duration_snapshot())?;
        let from = start.elapsed();
        while start.elapsed() < Duration::from_millis(until_ms) {
            cx.background_executor().timer(Duration::from_millis(50)).await;
            h.update(cx, |app, w, cx| {
                let player = app.playing_music.read(cx);
                focused &= w.is_window_active();
                paused &= !player.model.is_playing;
                on_page &= app.shell.read(cx).model.window.immersive && player.lyric_hint.pending;
            })?;
        }
        let (after, image, scale) = h.update(cx, |_, w, _| {
            (w.frame_duration_snapshot(), w.render_to_image(), w.scale_factor())
        })?;
        let image = image?;
        anyhow::ensure!(image.width() as f32 >= 330. * scale && image.height() as f32 >= 240. * scale,
            "hint outside captured image");
        // The fixed white bubble spans x=78..342, y=112..250 on the dark stage.
        let mut white = 0;
        for y in 120..240 {
            for x in 90..330 {
                let p = image.get_pixel((x as f32 * scale) as u32, (y as f32 * scale) as u32);
                if p[0].min(p[1]).min(p[2]) > 235 {
                    white += 1;
                }
            }
        }
        let mut phase = phase_delta(before, after)?;
        let complete = focused && paused && on_page && (white > 14000) == visible
            && from < Duration::from_millis(until_ms - 100)
            && (!idle || idle_frames(&phase));
        phase["name"] = json!(name);
        phase["whitePixels"] = json!(white);
        phase["focused"] = json!(focused);
        phase["paused"] = json!(paused);
        phase["onPage"] = json!(on_page);
        phase["complete"] = json!(complete);
        phases.push(phase);
        image.save(path.with_file_name(format!("{name}.png")))?;
    }
    report["complete"] = json!(idle_frames(&report["beforeHint"])
        && phases.iter().all(|phase| phase["complete"] == true));
    report["phases"] = json!(phases);
    fs::write(path, serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}

async fn measure_audio(
    h: MainWindow,
    rt: &TwilightRuntime,
    bridge: &Bridge,
    path: &Path,
    tour: Tour,
    soak: u32,
    track_secs: u32,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let frames = &bridge.frames;
    let pb = rt.app().playback();
    let mut report = h.update(cx, |v, w, cx| {
        if !matches!(tour, Tour::Open | Tour::Hint) {
            v.set_playing_page_open(true, cx);
        }
        w.activate_window();
        json!({"gpu":w.gpu_specs(), "scale":w.scale_factor(),
            "refreshHz": w.refresh_interval(cx).map(|d|1./d.as_secs_f64()),
            "backend":"bridge-pcm","track":"a1","trackSeconds":track_secs,"pid":std::process::id()})
    })?;
    let launched = Instant::now();
    while !h.update(cx, |_, w, _| w.is_window_active())? {
        anyhow::ensure!(
            launched.elapsed() < Duration::from_secs(10),
            "tour not activated"
        );
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
    cx.background_executor().timer(Duration::from_secs(3)).await;
    if tour == Tour::Open {
        return measure_open(h, frames, report, path, cx).await;
    }
    if tour == Tour::Focus {
        configure_scene(h, cx, true, true, true, true, 92)?;
        return focus::measure(h, rt, bridge, report, path, cx).await;
    }
    if tour == Tour::Hint {
        pb.pause()?;
        return measure_hint(h, report, path, cx).await;
    }
    let mut phases = vec![];
    let line_count = track_secs.div_ceil(2) as usize;
    let idle = std::env::var("TWILIGHT_GPUI_IDLE_SECONDS").map_or(Ok(4), |s| s.parse::<u64>())?;
    anyhow::ensure!(idle >= 4);
    for (name, words, fluid, bars, reactive, seconds) in [
        ("line", false, false, false, false, 8),
        ("words", true, false, false, false, 8),
        ("fluid", true, true, false, false, 8),
        ("bars", true, false, true, false, 8),
        ("combined", true, true, true, true, 8),
        ("paused", true, true, true, true, idle),
        ("resumed", true, true, true, true, u64::from(soak.max(8))),
        ("paused-home", true, false, false, false, idle),
    ] {
        let home = name == "paused-home";
        let paused = name == "paused" || home;
        match name {
            "paused" => {
                pb.pause()?;
            }
            "paused-home" => {
                pb.pause()?;
                report["exitPlayerMs"] = json!(switch_player(h, false, cx).await?);
            }
            "resumed" => {
                pb.play()?;
            }
            _ => {
                pb.seek(6.)?;
            }
        }
        if !paused && name != "resumed" {
            configure_scene(h, cx, words, fluid, bars, reactive, line_count)?;
        }
        // Exclude the fluid tail and control fade from the idle window.
        cx.background_executor()
            .timer(Duration::from_secs(if paused { 6 } else { 2 }))
            .await;
        let (before, pos, viewport) = h.update(cx, |v, w, cx| {
            (
                w.frame_duration_snapshot(),
                if home {
                    v.local_pages.read(cx).model.playback.position_sec
                } else {
                    v.playing_music.read(cx).model.position_sec
                },
                w.viewport_size(),
            )
        })?;
        let samples = gpui::profiler::gpu_samples::start();
        let cpu = cpu::Sample::start(Some(bridge.driver.as_handle()))?;
        let base = frames.load(Ordering::Relaxed);
        let start = Instant::now();
        let mut focused = true;
        let mut on_page = true;
        let mut energy = 0_f32;
        let mut signal = 0_f32;
        let mut changing = 0;
        let mut prev = vec![];
        let mut checkpoints = Vec::new();
        let mut continuous = true;
        while start.elapsed() < Duration::from_secs(seconds) {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            h.update(cx, |v, w, cx| {
                focused &= w.is_window_active() && w.viewport_size() == viewport;
                let shell = &v.shell.read(cx).model;
                on_page &= shell.window.immersive != home && shell.active_page_id == "local-home";
                energy = energy.max(v.playing_music.read(cx).stage.energy);
                let spectrum = &v.shell.read(cx).model.playback.spectrum;
                if *spectrum != prev {
                    changing += 1;
                    prev.clone_from(spectrum);
                    signal = spectrum.iter().copied().fold(signal, f32::max);
                }
                if name == "resumed" && seconds > 30
                    && start.elapsed().as_secs() >= (checkpoints.len() as u64 + 1) * 30
                {
                    let elapsed = start.elapsed().as_secs_f64();
                    let pcm = (frames.load(Ordering::Relaxed) - base) as f64 / 48000.;
                    let model = &v.playing_music.read(cx).model;
                    continuous &= model.is_playing && (pcm - elapsed).abs() < 0.5
                        && (model.position_sec - pos - elapsed).abs() < 0.5;
                    checkpoints.push(json!({"elapsed":elapsed,"nonSilentSec":pcm,
                        "position":model.position_sec,"focused":focused,"onPage":on_page,
                        "continuous":continuous}));
                }
            })?;
        }
        let elapsed = start.elapsed().as_secs_f64();
        let decoded = (frames.load(Ordering::Relaxed) - base) as f64 / 48000.;
        let times = samples.take();
        drop(samples);
        let (after, end, lease, lines, syllables, height, motion, playing) =
            h.update(cx, |v, w, cx| {
                let p = v.playing_music.read(cx);
                let g = twilight_shell::player_bar::resolve_player_bar_geometry(
                    &v.shell.read(cx).model,
                );
                (
                    w.frame_duration_snapshot(),
                    if home {
                        v.local_pages.read(cx).model.playback.position_sec
                    } else {
                        p.model.position_sec
                    },
                    v.spectrum_lease_active,
                    p.model.lines.len(),
                    p.model.lines.first().map_or(0, |l| l.words.len()),
                    g.visualizer_stage_height_px,
                    p.stage.backdrop == Fluid && p.stage.full_motion,
                    if home {
                        v.local_pages.read(cx).model.playback.is_playing
                    } else {
                        p.model.is_playing
                    },
                )
            })?;
        let mut phase = phase_delta(before, after)?;
        phase["cpu"] = cpu.finish()?;
        let scene_matches = home
            || (lines == line_count
                && (syllables > 0) == words
                && motion == fluid
                && (height > 0.) == bars);
        let complete = focused
            && continuous
            && on_page
            && scene_matches
            && playing != paused
            && if paused {
                (end - pos).abs() < 0.1 && decoded < 0.1 && !lease && idle_frames(&phase)
            } else {
                (end - pos - elapsed).abs() < 0.5
                    && (decoded - elapsed).abs() < 0.5
                    && times.len() > 10
                    && times.len() as u64 * 10 >= phase["presents"].as_u64().unwrap() * 9
                    && lease == (bars || reactive)
                    && (!bars || (signal > 0. && changing > 30))
                    && (!reactive || energy > 0.)
            };
        phase["name"] = json!(name);
        phase["complete"] = json!(complete);
        phase["gpuMs"] = gpu_distribution(times);
        if !checkpoints.is_empty() {
            phase["checkpoints"] = json!(checkpoints);
        }
        phase["playback"] = json!({"position":[pos,end],"elapsed":elapsed,"nonSilentSec":decoded,"playing":playing,
            "focused":focused,"onPage":on_page,"lines":lines,"words":syllables,"fluid":motion,"height":height,
            "peak":signal,"changes":changing,"energy":energy,"lease":lease,"viewport":[viewport.width.as_f32(),viewport.height.as_f32()]});
        println!(
            "{name}: {} gpu {} draw {} present {}",
            phase["playback"],
            phase["gpuMs"]["p95"],
            phase["drawMs"]["p95"],
            phase["presentMs"]["p95"]
        );
        phases.push(phase);
        report["phases"] = json!(phases);
        report["complete"] = json!(false);
        fs::write(path, serde_json::to_vec_pretty(&report)?)?;
        if matches!(name, "words" | "combined" | "paused" | "paused-home") {
            h.update(cx, |_, w, _| w.render_to_image())??
                .save(path.with_file_name(format!("{name}.png")))?;
        }
    }
    report["openPlayerMs"] = json!(switch_player(h, true, cx).await?);
    report["complete"] = json!(phases.iter().all(|p| p["complete"] == true));
    fs::write(path, serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}
