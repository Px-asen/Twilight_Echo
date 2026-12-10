//! Full native row action, SQLite queue, real FFmpeg WAV decoder and in-memory Bridge PCM.
use super::{
    lyrics_settings_probe::{click, frame, hidden},
    *,
};
use gpui::AsyncApp;
use serde_json::{Value, json};
use twilight_shell::hub_pages::{RadioPodcastAction as A, RadioPodcastTab};

fn receipt(rt: &TwilightRuntime) -> anyhow::Result<Value> {
    let state = rt.app().playback().snapshot();
    let w = state.window.ok_or_else(|| anyhow::anyhow!("empty queue"))?;
    let page =
        twilight_core::twilight_db::queue::read_queue_page(rt.app().db(), &w.queue.id, 0, 30)?;
    let native = rt.app().playback().native().unwrap();
    let eng = native.engine.playback_info()?;
    let route = native.router.committed_config();
    anyhow::ensure!(
        route.output.as_str() == "bridge-pcm" && eng.output_info.actual_backend == "bridge-pcm",
        "receipt refused: committed {}, negotiated {}",
        route.output.as_str(),
        eng.output_info.actual_backend
    );
    Ok(
        json!({"queue":w.queue.id,"kind":w.queue.source_kind,"current":w.current.map(|c|c.track_id),"next":w.next.map(|c|c.track_id),"ids":page.items.iter().map(|i|&i.track_id).collect::<Vec<_>>(),"engine":{"source":eng.source,"position":eng.position,"rate":eng.playback_rate,"codec":eng.codec,"state":eng.state,"reportedOutput":eng.output_backend,"actualOutput":eng.output_info.actual_backend},"clock":state.clock}),
    )
}
async fn wait(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    ready: impl Fn(&twilight_shell::hub_pages::RadioPodcastPageModel) -> bool,
) -> anyhow::Result<()> {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        let (ok, msg) = h.update(cx, |v, _, _| {
            let g = v.shared.lock().unwrap();
            let m = &g.radio_podcast;
            (
                ready(m) && !m.directory_busy && !m.podcast_busy && !m.form_busy,
                format!(
                    "{} {} {:?} {:?} {:?} names={:?}",
                    m.directory_query,
                    m.directory_busy,
                    m.notice,
                    m.error,
                    m.directory_error,
                    m.stations.iter().map(|s| &s.name).collect::<Vec<_>>()
                ),
            )
        })?;
        if ok {
            return Ok(());
        }
        anyhow::ensure!(Instant::now() < until, "page operation timed out: {msg}");
        frame(h, cx).await?;
    }
}
fn snap(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    out: &std::path::Path,
    name: &str,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, _| {
        hidden(w)?;
        w.render_to_image()?
            .save(out.join(format!("gpui-{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn top(h: WindowHandle<TwilightDesktopApp>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(px(490.), px(530.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(2000.))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
async fn press(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    id: &str,
) -> anyhow::Result<()> {
    for _ in 0..48 {
        frame(h, cx).await?;
        let b = cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|a| a.first())
                .copied()
        });
        let Some(b) = b else { continue };
        let y = b[1] + b[3] / 2.;
        if (70.0..705.0).contains(&y) {
            click(h, id, cx)?;
            return Ok(());
        }
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(490.), px(530.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                        px(0.),
                        px(if y > 705. { -130. } else { 130. }),
                    )),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
    }
    anyhow::bail!("cannot reach {id}")
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    let live_bar_mode = std::env::args().skip(2).any(|a| a == "--live-bar");
    let reopening = std::env::args().skip(2).any(|a| a == "--reopen");
    if !reopening {
        fs::create_dir(&out)?;
    } else if live_bar_mode {
        anyhow::ensure!(out.join("live-bar.json").is_file());
    } else {
        anyhow::ensure!(out.join("receipt.json").is_file());
    }
    let base = std::env::var("TWILIGHT_TEST_RADIO_BASE")?;
    let address = base
        .strip_prefix("http://127.0.0.1:")
        .ok_or_else(|| anyhow::anyhow!("loopback fixture required"))?;
    let _: u16 = address.parse()?;
    let profile = out.join("profile");
    if !reopening {
        fs::create_dir(&profile)?;
    }
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.as_path());
        std::env::set_var("NO_PROXY", "localhost,127.0.0.1");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(profile.as_path(), None);
    cfg.bundled_plugins_dir = Some(profile.as_path().join("none"));
    cfg.auto_activate_bundled_providers = false;
    cfg.radio_mirrors = Some(vec![base.clone()]);
    let rt = TwilightRuntime::new(cfg)?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.playback_resume_mode = twilight_core::PlaybackResumeMode::TrackAndPosition;
        s.watch_library = false;
        s.software_volume = 0.8;
        s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
    })?;
    let engine = Arc::new(twilight_core::tae::Engine::new()?);
    rt.app().attach_native_engine(engine.clone())?;
    let bridge = twilight_core::tae::OutputConfig {
        output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    engine.set_output_backend(&bridge.output)?;
    engine.set_output_device(&bridge.device_id)?;
    engine.set_output_config(&bridge)?;
    let route = rt.app().playback().apply_output_config(bridge)?;
    anyhow::ensure!(
        route.committed_config.output.as_str() == "bridge-pcm"
            && route.committed_config.device_id == "48000/2",
        "refusing to start: router did not commit the in-memory output"
    );
    let wall = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as i64;
    rt.app().playback().tick(wall)?;
    let confirmed = engine.playback_info()?;
    fs::write(
        out.join("bridge-preflight.json"),
        serde_json::to_vec_pretty(
            &json!({"committed":route.committed_config,"reported":confirmed.output_backend,"actual":confirmed.output_info.actual_backend,"rate":confirmed.playback_rate,"directMode":rt.app().playback().native().unwrap().dsp.processing().direct_mode}),
        )?,
    )?;
    anyhow::ensure!(
        confirmed.output_info.actual_backend == "bridge-pcm",
        "refusing to play: backend is {:?}",
        confirmed.output_info.actual_backend
    );
    let _ex = tokio::runtime::Runtime::new()?;

    let done = Arc::new(Mutex::new(None));
    let ret = done.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        twilight_ui::ActiveThemeState::init_global(cx);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default()).publish(cx);
        cx.spawn(async move |cx| {
            let result = exercise(cx, rt, base, out, reopening).await;
            *done.lock().unwrap() = Some(result);
            cx.update(|c| c.quit());
        })
        .detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no radio receipt"))?
}

async fn exercise(
    cx: &mut AsyncApp,
    rt: Arc<TwilightRuntime>,
    base: String,
    out: PathBuf,
    reopening: bool,
) -> anyhow::Result<()> {
    let h = cx.update(|cx| {
        let mut o = main_window_options(cx);
        // Exercise the responsive component below the normal 760px shell minimum in a real HWND.
        o.window_min_size = Some(gpui::size(px(400.), px(500.)));
        o.show = false;
        o.focus = false;
        cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
    })?;
    let raw = h.update(cx, |_, w, _| {
        hidden(w)?;
        Ok::<_, anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)
    })??;
    cx.background_executor()
        .spawn(async move { super::settings_navigation_probe::size_hidden(raw, 1300, 840) })
        .await?;
    let action = |a: A, cx: &mut AsyncApp| h.update(cx, |v, _, cx| v.handle_radio_action(a, cx));
    h.update(cx, |v, _, cx| v.navigate_to_page("radio", cx))?;
    wait(h, cx, |m| !m.directory_busy).await?;
    frame(h, cx).await?;
    let put = |a: A, cx: &mut AsyncApp| h.update(cx, |v, _, cx| v.handle_radio_action(a, cx));
    let page =
        |cx: &mut AsyncApp| h.update(cx, |v, _, _| v.shared.lock().unwrap().radio_podcast.clone());
    if std::env::args().skip(2).any(|a| a == "--live-bar") {
        return live_bar(h, cx, &rt, &base, &out, reopening).await;
    }
    if reopening {
        wait(h, cx, |m| m.stations.len() == 4).await?;
        let prev: Value = serde_json::from_slice(&fs::read(out.join("receipt.json"))?)?;
        let rows = page(cx)?.stations;
        anyhow::ensure!(
            serde_json::to_value(&rows)? == prev["stations"],
            "cold process returned different station IDs, order or HTTP permissions"
        );
        let state = rt.app().playback().snapshot();
        let current = state
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .unwrap();
        anyhow::ensure!(
            current.track_id == prev["played"][1]["receipt"]["current"].as_str().unwrap()
                && state.window.as_ref().unwrap().queue.id
                    == prev["played"][1]["receipt"]["queue"].as_str().unwrap()
                && state.clock.position >= 0.
                && state.clock.position < 3.
                && state.clock.state == twilight_core::playback::PlaybackTransportState::Paused
        );
        snap(h, cx, &out, "reopened")?;
        rt.app().playback().play()?;
        let hz = tone_pcm(&rt, cx, 660.).await?;
        rt.app().playback().pause()?;
        fs::write(
            out.join("reopen.json"),
            serde_json::to_vec_pretty(
                &json!({"separateProcess":std::process::id(),"stations":rows,"restoredTrack":current.track_id,"queue":prev["played"][1]["receipt"]["queue"],"position":state.clock.position,"resumedHz":hz}),
            )?,
        )?;
        return Ok(());
    }
    // Directory query input plus real button. Let the old HTTP response return after the new one.
    fill(h, "rp-dir-in", "slow", cx).await?;
    press(h, cx, "rp-dir-search").await?;
    fill(h, "rp-dir-in", "coast", cx).await?;
    press(h, cx, "rp-dir-search").await?;
    wait(h, cx, |m| {
        m.directory_results.len() == 1 && m.directory_results[0].station_uuid == "north"
    })
    .await?;
    cx.background_executor()
        .timer(Duration::from_millis(3400))
        .await;
    anyhow::ensure!(page(cx)?.directory_results[0].station_uuid == "north");
    snap(h, cx, &out, "directory")?;
    press(h, cx, "rp-dir-add-0").await?;
    wait(h, cx, |m| {
        m.error.as_ref().is_some_and(|e| e.contains("HTTP")) && m.stations.is_empty()
    })
    .await?;
    top(h, cx).await?;
    snap(h, cx, &out, "consent")?;
    press(h, cx, "rp-allow-http").await?;
    press(h, cx, "rp-dir-add-0").await?;
    wait(h, cx, |m| m.stations.len() == 1).await?;
    let north = page(cx)?.stations[0].id.clone();
    // Real multiline inputs; one already-saved URL, one valid case-sensitive sibling, one invalid scheme.
    let m3u = format!(
        "#EXTM3U\n#EXTINF:-1,同名海岸 FM\n{base}/Coast.wav\n#EXTINF:-1,同名海岸 FM\n{base}/coast.wav\nfile:///not-a-radio"
    );
    fill(h, "rp-m3u-in", &m3u, cx).await?;
    press(h, cx, "rp-import-m3u").await?;
    wait(h, cx, |m| {
        m.stations.len() == 2 && m.m3u_pls_input.is_empty()
    })
    .await?;
    let south = page(cx)?.stations[0].id.clone();
    anyhow::ensure!(north != south && page(cx)?.stations[0].name == page(cx)?.stations[1].name);
    let pls = format!(
        "[playlist]\nFile1={base}/coast.wav\nTitle1=重复\nFile2={base}/spare.wav\nTitle2=港口备用\nFile3=file:///invalid"
    );
    fill(h, "rp-m3u-in", &pls, cx).await?;
    press(h, cx, "rp-import-m3u").await?;
    wait(h, cx, |m| {
        m.stations.len() == 3 && m.m3u_pls_input.is_empty()
    })
    .await?;
    fill(h, "rp-m3u-in", &pls, cx).await?;
    press(h, cx, "rp-import-m3u").await?;
    wait(h, cx, |m| {
        m.notice.as_ref().is_some_and(|e| e.contains("没有新增"))
            && m.stations.len() == 3
            && m.m3u_pls_input.is_empty()
    })
    .await?;
    top(h, cx).await?;
    snap(h, cx, &out, "import")?;
    fill(h, "rp-name-in", "离线的电台", cx).await?;
    fill(h, "rp-url-in", &format!("{base}/broken.wav"), cx).await?;
    press(h, cx, "rp-add-station").await?;
    wait(h, cx, |m| {
        m.stations.len() == 4 && !m.allow_insecure_http && m.station_url_input.is_empty()
    })
    .await?;
    let broken = page(cx)?.stations[0].id.clone();
    let index = |id: &str, cx: &mut AsyncApp| {
        page(cx)
            .unwrap()
            .stations
            .iter()
            .position(|s| s.id == id)
            .unwrap()
    };
    let mut played = Vec::new();
    for (id, tone) in [(&north, 330.), (&south, 660.)] {
        let n = index(id, cx);
        press(h, cx, &format!("rp-play-st-{n}")).await?;
        wait(h, cx, |m| {
            m.active_station_id.as_ref() == Some(id) && m.error.is_none()
        })
        .await?;
        let r = receipt(&rt)?;
        anyhow::ensure!(
            r["ids"].as_array().unwrap().len() == 1 && r["current"] == format!("radio:{id}")
        );
        played.push(json!({"receipt":r,"hz":tone_pcm(&rt,cx,tone).await?}));
    }
    top(h, cx).await?;
    snap(h, cx, &out, "playing")?;
    let n = index(&broken, cx);
    press(h, cx, &format!("rp-play-st-{n}")).await?;
    wait(h, cx, |m| {
        m.error.is_some() && m.active_station_id.as_ref() == Some(&broken)
    })
    .await?;
    let after = receipt(&rt)?;
    anyhow::ensure!(
        after["queue"] != played[1]["receipt"]["queue"]
            && after["current"] == format!("radio:{broken}")
            && after["ids"].as_array().unwrap().len() == 1
            && after["engine"]["state"] == "stopped",
        "native rejection did not stop the attempted station: {after}"
    );
    top(h, cx).await?;
    snap(h, cx, &out, "rejected")?;
    // A nonexistent saved ID fails before native Load, so its attempt cannot replace the current occurrence.
    let prev = after.clone();
    put(A::PlayStation("removed-before-load".into()), cx)?;
    wait(h, cx, |m| {
        m.error.as_ref().is_some_and(|s| s.contains("已不存在"))
    })
    .await?;
    anyhow::ensure!(receipt(&rt)?["queue"] == prev["queue"]);
    rt.app()
        .playback()
        .save_playback_session(twilight_core::PlaybackResumeMode::TrackAndPosition)?;
    // A delayed response cannot reappear after switching tabs or leaving and reopening the page.
    for leave in [false, true] {
        put(
            A::UpdateDirectoryQuery(if leave { "slow-away" } else { "slow-tab" }.into()),
            cx,
        )?;
        put(A::SearchDirectory, cx)?;
        if leave {
            h.update(cx, |v, _, cx| {
                v.navigate_to_page("allSongs", cx);
                v.navigate_to_page("radio", cx);
            })?;
        } else {
            action(A::SelectTab(RadioPodcastTab::Podcast), cx)?;
            action(A::SelectTab(RadioPodcastTab::Radio), cx)?;
        }
        cx.background_executor()
            .timer(Duration::from_millis(3400))
            .await;
        frame(h, cx).await?;
        anyhow::ensure!(page(cx)?.directory_results.is_empty() && !page(cx)?.directory_busy);
    }
    put(A::UpdateDirectoryQuery("empty".into()), cx)?;
    put(A::SearchDirectory, cx)?;
    wait(h, cx, |m| {
        m.directory_error.as_deref() == Some("未找到匹配电台")
    })
    .await?;
    let path = rt.radio().store_path().to_owned();
    let saved: Value = serde_json::from_slice(&fs::read(&path)?)?;
    let reader = twilight_core::twilight_network::RadioService::new(path);
    let reopened =
        gpui_tokio::Tokio::spawn(cx, async move { reader.list_stations().await }).await??;
    let rows = page(cx)?.stations;
    anyhow::ensure!(
        reopened
            .iter()
            .map(|r| (&r.id, &r.url, r.allow_insecure_http))
            .eq(rows
                .iter()
                .map(|r| (&r.id, &r.stream_url, r.allow_insecure_http)))
    );

    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"saved":saved,"stations":rows,"first":north,"second":south,"broken":broken,"played":played,"afterFailure":after,"missingIdRetained":true,"directoryLimits":20,"tabAndNavigationDiscarded":true}),
        )?,
    )?;
    Ok(())
}
async fn fill(
    h: WindowHandle<TwilightDesktopApp>,
    id: &str,
    value: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    press(h, cx, id).await?;
    super::lyrics_settings_probe::key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, c| {
        hidden(w)?;
        let mut k = gpui::Keystroke::parse("x")?;
        k.key_char = Some(value.to_owned());
        w.dispatch_keystroke(k, c);
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await?;
    let actual = h.update(cx, |v, _, _| {
        let g = v.shared.lock().unwrap();
        let m = &g.radio_podcast;
        match id {
            "rp-dir-in" => &m.directory_query,
            "rp-name-in" => &m.station_name_input,
            "rp-url-in" => &m.station_url_input,
            _ => &m.m3u_pls_input,
        }
        .clone()
    })?;
    anyhow::ensure!(
        actual == value,
        "{id} field read back {actual:?}, expected {value:?}"
    );
    Ok(())
}
async fn tone_pcm(rt: &TwilightRuntime, cx: &mut AsyncApp, expected: f64) -> anyhow::Result<f64> {
    let e = &rt.app().playback().native().unwrap().engine;
    let start = Instant::now();
    let mut signal = Vec::new();
    let mut rate = 0;
    loop {
        anyhow::ensure!(e.playback_info()?.output_info.actual_backend == "bridge-pcm");
        if let Some(p) = e.pull_bridge_pcm_timeline(2048, 2, 16384)? {
            let c = p.pcm_info.channels as usize;
            rate = p.pcm_info.sample_rate;
            if c > 0 {
                signal.extend(p.pcm_samples.iter().step_by(c).copied());
            }
        }
        if signal.iter().filter(|v| v.abs() > 0.025).count() > 3500 {
            break;
        }
        anyhow::ensure!(start.elapsed() < Duration::from_secs(12), "no network PCM");
        cx.background_executor()
            .timer(Duration::from_millis(14))
            .await;
    }
    let at = signal.iter().position(|v| v.abs() > 0.01).unwrap();
    let z = signal[at..]
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] <= 0. && w[1] > 0.)
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    let hz = (z.len() - 1) as f64 * rate as f64 / (z.last().unwrap() - z[0]) as f64;
    anyhow::ensure!((hz - expected).abs() < 3., "wrong WAV: {hz}");
    Ok(hz)
}

fn write_ondemand_wav(path: &std::path::Path, seconds: u32, hz: f64) -> anyhow::Result<()> {
    let rate = 48_000_u32;
    let frames = rate * seconds;
    let bytes_len = frames * 2;
    let mut wav = Vec::with_capacity(44 + bytes_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(bytes_len + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes_len.to_le_bytes());
    for i in 0..frames {
        let sample = (10_000.0 * (i as f64 * 2.0 * std::f64::consts::PI * hz / rate as f64).sin()).round() as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    fs::write(path, wav)?;
    Ok(())
}

async fn exercise_live_rail_rejection(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    rt: &TwilightRuntime,
    include_keys: bool,
) -> anyhow::Result<Vec<Value>> {
    let q = h.update(cx, |v, _, _| v.event_queue.clone())?;
    let mut actions = Vec::new();
    for (kind, ratios) in [
        ("click", vec![0.82f32]),
        ("drag", vec![0.18, 0.38, 0.63, 0.91]),
    ] {
        rt.app().playback().tick(now_epoch_ms())?;
        let before = receipt(rt)?;
        let start = Instant::now();
        let (bounds, seek_count) = cx.update_window(h.into(), |_, w, c| {
            hidden(w)?;
            let b = c.global::<twilight_ui::audit::NativeUiAudit>().elements["pb-standard-seek"][0];
            anyhow::ensure!(
                b[2] > 130. && b[3] >= 8. && b[1] > 650.,
                "not the visible main progress rail: {b:?}"
            );
            let pt = |fraction: f32| gpui::point(px(b[0] + b[2] * fraction), px(b[1] + b[3] * 0.5));
            let count = || {
                q.lock()
                    .unwrap()
                    .iter()
                    .filter(|e| matches!(e, AppEvent::Shell(ShellAction::SeekRatio(_))))
                    .count()
            };
            let base_count = count();
            w.dispatch_event(
                gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position: pt(ratios[0]),
                    ..Default::default()
                }),
                c,
            );
            w.dispatch_event(
                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                    button: gpui::MouseButton::Left,
                    position: pt(ratios[0]),
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
            for f in ratios.iter().skip(1) {
                w.dispatch_event(
                    gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                        position: pt(*f),
                        pressed_button: Some(gpui::MouseButton::Left),
                        ..Default::default()
                    }),
                    c,
                );
            }
            w.dispatch_event(
                gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                    button: gpui::MouseButton::Left,
                    position: pt(*ratios.last().unwrap()),
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
            Ok::<_, anyhow::Error>((b, count().saturating_sub(base_count)))
        })??;
        frame(h, cx).await?;
        rt.app().playback().tick(now_epoch_ms())?;
        let after = receipt(rt)?;
        let elapsed = start.elapsed().as_secs_f64();
        let b = before["engine"]["position"].as_f64().unwrap();
        let a = after["engine"]["position"].as_f64().unwrap();
        let record = json!({"input":kind,"rail":bounds,"fractions":ratios,"seekActions":seek_count,"before":before,"after":after,"elapsedSeconds":elapsed});
        actions.push(record);
        anyhow::ensure!(
            seek_count == 0
                && after["clock"]["epoch"] == before["clock"]["epoch"]
                && after["current"] == before["current"]
                && after["engine"]["state"] == "playing"
                && a >= b - 0.05
                && a - b <= elapsed + 0.35,
            "live {kind} emitted seek or jumped: {}",
            actions.last().unwrap()
        );
    }
    if include_keys {
        for key_name in ["right", "left"] {
            rt.app().playback().tick(now_epoch_ms())?;
            let before = receipt(rt)?;
            let start = Instant::now();
            let (bounds, seek_count) = cx.update_window(h.into(), |_, w, c| {
                hidden(w)?;
                let b = c.global::<twilight_ui::audit::NativeUiAudit>().elements["pb-standard-seek"][0];
                let count = || {
                    q.lock()
                        .unwrap()
                        .iter()
                        .filter(|e| matches!(e, AppEvent::Shell(ShellAction::SeekRatio(_))))
                        .count()
                };
                let base_count = count();
                let stroke = gpui::Keystroke::parse(key_name)?;
                w.dispatch_keystroke(stroke.clone(), c);
                w.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }), c);
                Ok::<_, anyhow::Error>((b, count().saturating_sub(base_count)))
            })??;
            frame(h, cx).await?;
            rt.app().playback().tick(now_epoch_ms())?;
            let after = receipt(rt)?;
            let elapsed = start.elapsed().as_secs_f64();
            let b = before["engine"]["position"].as_f64().unwrap();
            let a = after["engine"]["position"].as_f64().unwrap();
            let record = json!({"input":format!("key-{key_name}"),"rail":bounds,"seekActions":seek_count,"before":before,"after":after,"elapsedSeconds":elapsed});
            actions.push(record);
            anyhow::ensure!(
                seek_count == 0
                    && after["clock"]["epoch"] == before["clock"]["epoch"]
                    && after["current"] == before["current"]
                    && after["engine"]["state"] == "playing"
                    && a >= b - 0.05
                    && a - b <= elapsed + 0.35,
                "live key-{key_name} emitted seek or jumped: {}",
                actions.last().unwrap()
            );
        }
    }
    Ok(actions)
}

/// A seekable 24-second PCM file presented as a live station: a click near the end
/// would really jump the decoder if mouse input escaped the live-only rail.
async fn live_bar(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    rt: &TwilightRuntime,
    base: &str,
    out: &std::path::Path,
    reopening: bool,
) -> anyhow::Result<()> {
    if !reopening {
        fill(h, "rp-name-in", "同名海岸 FM", cx).await?;
        fill(h, "rp-url-in", &format!("{base}/coast.wav"), cx).await?;
        press(h, cx, "rp-allow-http").await?;
        press(h, cx, "rp-add-station").await?;
        wait(h, cx, |m| m.stations.len() == 1 && !m.allow_insecure_http).await?;
        press(h, cx, "rp-play-st-0").await?;
        wait(h, cx, |m| {
            m.active_station_id.is_some() && m.error.is_none()
        })
        .await?;
        let hz = tone_pcm(rt, cx, 660.).await?;
        let until = Instant::now() + Duration::from_secs(8);
        let initial = loop {
            rt.app().playback().tick(now_epoch_ms())?;
            frame(h, cx).await?;
            let p = h.update(cx, |v, _, cx| v.shell.read(cx).model.playback.clone())?;
            if p.is_live && p.is_playing && p.duration_sec > 23.9 {
                break p;
            }
            anyhow::ensure!(
                Instant::now() < until,
                "radio rail never got a finite decoded duration: {p:?}"
            );
        };
        let actions = exercise_live_rail_rejection(h, cx, rt, true).await?;
        snap(h, cx, out, "live-bar")?;
        rt.app().playback().pause()?;
        rt.app().playback().tick(now_epoch_ms())?;
        rt.app()
            .playback()
            .save_playback_session(twilight_core::PlaybackResumeMode::TrackAndPosition)?;
        fs::write(
            out.join("live-bar.json"),
            serde_json::to_vec_pretty(
                &json!({"mode":"standard","live":initial.is_live,"finiteDuration":initial.duration_sec,"hz":hz,"actions":actions}),
            )?,
        )?;
        rt.app().prepare_shutdown()?;
        return Ok(());
    }

    // (b) Reopened / restored radio queue cold check
    wait(h, cx, |m| m.stations.len() == 1).await?;
    let restored_snap = rt.app().playback().snapshot();
    let restored_track = restored_snap
        .window
        .as_ref()
        .and_then(|w| w.current.as_ref())
        .map(|c| c.track_id.clone())
        .unwrap_or_default();
    anyhow::ensure!(
        restored_track.starts_with("radio:"),
        "expected restored radio track, got {restored_track:?}"
    );
    rt.app().playback().play()?;
    let hz_reopened = tone_pcm(rt, cx, 660.).await?;
    let until = Instant::now() + Duration::from_secs(8);
    let reopened_state = loop {
        rt.app().playback().tick(now_epoch_ms())?;
        frame(h, cx).await?;
        let p = h.update(cx, |v, _, cx| v.shell.read(cx).model.playback.clone())?;
        if p.is_live && p.is_playing && p.duration_sec > 23.9 {
            break p;
        }
        anyhow::ensure!(
            Instant::now() < until,
            "reopened radio rail never got finite decoded duration: {p:?}"
        );
    };
    let reopened_actions = exercise_live_rail_rejection(h, cx, rt, true).await?;
    snap(h, cx, out, "live-bar-reopened")?;
    fs::write(
        out.join("live-bar-reopened.json"),
        serde_json::to_vec_pretty(
            &json!({"mode":"standard","reopened":true,"restoredTrack":restored_track,"live":reopened_state.is_live,"finiteDuration":reopened_state.duration_sec,"hz":hz_reopened,"actions":reopened_actions}),
        )?,
    )?;

    // (c) Normal on-demand finite track seek verification (click, drag, keyboard)
    let ondemand_wav = out.join("ondemand.wav");
    write_ondemand_wav(&ondemand_wav, 26, 440.0)?;
    let item = twilight_core::twilight_db::queue::QueueInsertItem {
        track_id: "local:ondemand-seek".into(),
        snapshot_json: Some(
            json!({
                "id": "local:ondemand-seek",
                "title": "On-Demand Seek Check",
                "artist": "Twilight Test",
                "source": ondemand_wav,
                "duration": 26.0
            })
            .to_string(),
        ),
    };
    rt.app().playback().load_tracks(
        &[item],
        0,
        twilight_core::PlaybackOrderMode::Sequential,
        "ondemand",
        true,
    )?;
    let hz_ondemand = tone_pcm(rt, cx, 440.).await?;
    let until = Instant::now() + Duration::from_secs(8);
    let ondemand_initial = loop {
        rt.app().playback().tick(now_epoch_ms())?;
        frame(h, cx).await?;
        let p = h.update(cx, |v, _, cx| v.shell.read(cx).model.playback.clone())?;
        if !p.is_live && p.is_playing && p.duration_sec > 23.9 {
            break p;
        }
        anyhow::ensure!(
            Instant::now() < until,
            "ondemand track did not reach non-live finite state: {p:?}"
        );
    };
    let q = h.update(cx, |v, _, _| v.event_queue.clone())?;
    let mut ondemand_actions = Vec::new();
    for (kind, ratios, expect_target) in [
        ("click", vec![0.50f32], 0.50_f64),
        ("drag", vec![0.20f32, 0.38f32, 0.62f32, 0.75f32], 0.75_f64),
    ] {
        rt.app().playback().tick(now_epoch_ms())?;
        let before = receipt(rt)?;
        let (bounds, pending_ratios) = cx.update_window(h.into(), |_, w, c| {
            hidden(w)?;
            let b = c.global::<twilight_ui::audit::NativeUiAudit>().elements["pb-standard-seek"][0];
            let pt = |fraction: f32| gpui::point(px(b[0] + b[2] * fraction), px(b[1] + b[3] * 0.5));
            let base_count = q.lock().unwrap().len();
            w.dispatch_event(
                gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position: pt(ratios[0]),
                    ..Default::default()
                }),
                c,
            );
            w.dispatch_event(
                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                    button: gpui::MouseButton::Left,
                    position: pt(ratios[0]),
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
            for f in ratios.iter().skip(1) {
                w.dispatch_event(
                    gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                        position: pt(*f),
                        pressed_button: Some(gpui::MouseButton::Left),
                        ..Default::default()
                    }),
                    c,
                );
            }
            let emitted: Vec<f32> = q
                .lock()
                .unwrap()
                .iter()
                .skip(base_count)
                .filter_map(|e| match e {
                    AppEvent::Shell(ShellAction::SeekRatio(r)) => Some(*r),
                    _ => None,
                })
                .collect();
            Ok::<_, anyhow::Error>((b, emitted))
        })??;
        anyhow::ensure!(pending_ratios.is_empty(), "standard {kind} sought before release: {pending_ratios:?}");
        // Let real playback projection and paints run while the pointer is held.
        // The preview must survive those frames without moving the decoder.
        frame(h, cx).await?;
        rt.app().playback().tick(now_epoch_ms())?;
        let held = receipt(rt)?;
        anyhow::ensure!(held["clock"]["epoch"] == before["clock"]["epoch"], "held scrub changed transport epoch");
        anyhow::ensure!(
            (held["engine"]["position"].as_f64().unwrap() - before["engine"]["position"].as_f64().unwrap()).abs() < 0.01,
            "held scrub moved the Bridge decoder before release"
        );
        if kind == "drag" { snap(h, cx, out, "ondemand-drag-preview")?; }
        let emitted_ratios = cx.update_window(h.into(), |_, w, c| {
            hidden(w)?;
            let base_count = q.lock().unwrap().len();
            // Release above the bar for the drag case: the shell owns pointer release.
            let p = gpui::point(px(bounds[0] + bounds[2] * *ratios.last().unwrap()), px(bounds[1] + if kind == "drag" { -100.0 } else { bounds[3] * 0.5 }));
            w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left, position: p, click_count: 1, ..Default::default()
            }), c);
            Ok::<_, anyhow::Error>(q.lock().unwrap().iter().skip(base_count).filter_map(|e| match e {
                AppEvent::Shell(ShellAction::SeekRatio(r)) => Some(*r), _ => None,
            }).collect::<Vec<_>>())
        })??;
        frame(h, cx).await?;
        rt.app().playback().tick(now_epoch_ms())?;
        let after = receipt(rt)?;
        let pos = after["engine"]["position"].as_f64().unwrap();
        let expected_sec = expect_target * ondemand_initial.duration_sec;
        ondemand_actions.push(json!({
            "input": kind,
            "rail": bounds,
            "fractions": ratios,
            "emittedRatios": emitted_ratios,
            "pendingRatios": pending_ratios,
            "held": held,
            "expectedSec": expected_sec,
            "afterPos": pos,
            "before": before,
            "after": after
        }));
        anyhow::ensure!(
            emitted_ratios.len() == 1 && (pos - expected_sec).abs() < 0.1,
            "ondemand {kind} failed to seek: {}",
            ondemand_actions.last().unwrap()
        );
    }

    // Keyboard ArrowRight / ArrowLeft on focused pb-standard-seek
    rt.app().playback().tick(now_epoch_ms())?;
    let (key_bounds, _) = cx.update_window(h.into(), |_, w, c| {
        hidden(w)?;
        let b = c.global::<twilight_ui::audit::NativeUiAudit>().elements["pb-standard-seek"][0];
        let pt = gpui::point(px(b[0] + b[2] * 0.50), px(b[1] + b[3] * 0.5));
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: pt,
                click_count: 1,
                ..Default::default()
            }),
            c,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position: pt,
                click_count: 1,
                ..Default::default()
            }),
            c,
        );
        Ok::<_, anyhow::Error>((b, ()))
    })??;
    frame(h, cx).await?;
    rt.app().playback().tick(now_epoch_ms())?;
    let before_key = receipt(rt)?;
    let mut key_emitted = Vec::new();
    let mut key_positions = Vec::new();
    for key_name in ["right", "right", "left"] {
        let before_step = receipt(rt)?;
        let step_emitted = cx.update_window(h.into(), |_, w, c| {
            hidden(w)?;
            let base_count = q.lock().unwrap().len();
            let stroke = gpui::Keystroke::parse(key_name)?;
            w.dispatch_keystroke(stroke.clone(), c);
            w.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }), c);
            let emitted: Vec<f32> = q
                .lock()
                .unwrap()
                .iter()
                .skip(base_count)
                .filter_map(|e| match e {
                    AppEvent::Shell(ShellAction::SeekRatio(r)) => Some(*r),
                    _ => None,
                })
                .collect();
            Ok::<_, anyhow::Error>(emitted)
        })??;
        anyhow::ensure!(step_emitted.len() == 1, "{key_name} emitted {} seeks", step_emitted.len());
        let expected = f64::from(step_emitted[0]) * ondemand_initial.duration_sec;
        key_emitted.extend(step_emitted);
        frame(h, cx).await?;
        let after_step = receipt(rt)?;
        let actual = after_step["engine"]["position"].as_f64().unwrap();
        let old = before_step["engine"]["position"].as_f64().unwrap();
        let delta = if key_name == "left" { -0.1 } else { 0.1 };
        anyhow::ensure!((actual - expected).abs() < 0.01 && (actual - old - delta).abs() < 0.01, "{key_name} position {old} -> {actual}, expected {expected}");
        key_positions.push(json!({"key":key_name,"beforeSec":old,"expectedSec":expected,"actualSec":actual}));
    }
    rt.app().playback().tick(now_epoch_ms())?;
    let after_key = receipt(rt)?;
    ondemand_actions.push(json!({
        "input": "keyboard-arrows",
        "rail": key_bounds,
        "emittedRatios": key_emitted,
        "positions": key_positions,
        "before": before_key,
        "after": after_key
    }));
    anyhow::ensure!(
        key_emitted.len() == 3,
        "ondemand keyboard ArrowRight/ArrowLeft did not emit SeekRatio: {}",
        ondemand_actions.last().unwrap()
    );

    snap(h, cx, out, "live-bar-ondemand")?;
    fs::write(
        out.join("live-bar-ondemand.json"),
        serde_json::to_vec_pretty(&json!({
            "mode": "standard",
            "live": ondemand_initial.is_live,
            "finiteDuration": ondemand_initial.duration_sec,
            "hz": hz_ondemand,
            "actions": ondemand_actions
        }))?,
    )?;

    for mode in ["mini", "compact", "standard"] {
        rt.app().update_settings(|s| s.player_bar = Some(json!({"mode":mode,"modeSource":"user","visibility":"visible"})))?;
        h.update(cx, |v, _, c| v.sync_shell_chrome(c))?;
        frame(h, cx).await?;
        let actual = h.update(cx, |v, _, c| v.shell.read(c).model.player_bar_mode)?;
        anyhow::ensure!(serde_json::to_value(actual)? == json!(mode), "requested {mode} but rendered {actual:?}");
        cx.update_window(h.into(), |_, _, c| {
            let expected = format!("pb-{mode}-seek");
            anyhow::ensure!(c.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key(&expected), "missing {expected}");
            Ok::<_, anyhow::Error>(())
        })??;
        snap(h, cx, out, &format!("ondemand-bar-{mode}"))?;
    }

    // A pending standard scrub belongs to its queue occurrence. Replacing it with
    // a station must discard the preview, including a later release outside the bar.
    cx.update_window(h.into(), |_, w, c| {
        hidden(w)?;
        w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: gpui::point(px(key_bounds[0] + key_bounds[2] * 0.8), px(key_bounds[1] + key_bounds[3] * 0.5)),
            click_count: 1, ..Default::default()
        }), c);
        Ok::<_, anyhow::Error>(())
    })??;
    let station = h.update(cx, |v, _, _| v.shared.lock().unwrap().radio_podcast.stations[0].id.clone())?;
    h.update(cx, |v, _, c| v.handle_radio_action(A::PlayStation(station), c))?;
    wait(h, cx, |m| m.active_station_id.is_some() && m.error.is_none()).await?;
    let resumed_hz = tone_pcm(rt, cx, 660.).await?;
    frame(h, cx).await?;
    let switch_before = receipt(rt)?;
    let stale_seeks = cx.update_window(h.into(), |_, w, c| {
        hidden(w)?;
        let start = q.lock().unwrap().len();
        w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
            position: gpui::point(px(key_bounds[0] + key_bounds[2] * 0.9), px(key_bounds[1] - 100.)),
            pressed_button: Some(gpui::MouseButton::Left), ..Default::default()
        }), c);
        w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: gpui::point(px(key_bounds[0] + key_bounds[2] * 0.9), px(key_bounds[1] - 100.)),
            click_count: 1, ..Default::default()
        }), c);
        Ok::<_, anyhow::Error>(q.lock().unwrap().iter().skip(start).filter(|e| matches!(e, AppEvent::Shell(ShellAction::SeekRatio(_)))).count())
    })??;
    frame(h, cx).await?;
    let switch_after = receipt(rt)?;
    anyhow::ensure!(stale_seeks == 0 && switch_after["clock"]["epoch"] == switch_before["clock"]["epoch"], "old scrub sought in the replacement station");
    snap(h, cx, out, "scrub-cancelled-by-radio")?;
    fs::write(out.join("scrub-cancelled-by-radio.json"), serde_json::to_vec_pretty(&json!({"seekActions":stale_seeks,"hz":resumed_hz,"before":switch_before,"after":switch_after}))?)?;

    for mode in ["mini", "compact", "standard"] {
        rt.app().update_settings(|s| s.player_bar = Some(json!({"mode":mode,"modeSource":"user","visibility":"visible"})))?;
        h.update(cx, |v, _, c| v.sync_shell_chrome(c))?;
        frame(h, cx).await?;
        let actual = h.update(cx, |v, _, c| v.shell.read(c).model.player_bar_mode)?;
        anyhow::ensure!(serde_json::to_value(actual)? == json!(mode), "requested {mode} but rendered {actual:?}");
        cx.update_window(h.into(), |_, _, c| {
            let expected = format!("pb-{mode}-seek");
            anyhow::ensure!(c.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key(&expected), "missing {expected}");
            Ok::<_, anyhow::Error>(())
        })??;
        snap(h, cx, out, &format!("live-bar-{mode}"))?;
    }
    rt.app().playback().pause()?;
    rt.app().prepare_shutdown()?;
    Ok(())
}
