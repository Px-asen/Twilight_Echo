//! Full native row action, SQLite queue, real FFmpeg WAV decoder and in-memory Bridge PCM.
use super::{
    lyrics_settings_probe::{click, frame, hidden},
    *,
};
use gpui::AsyncApp;
use serde_json::{Value, json};
use twilight_shell::hub_pages::{RadioPodcastAction as A, RadioPodcastTab};
#[path = "podcast_fixture.rs"]
mod fixture;
#[path = "podcast_progress_probe.rs"]
mod progress;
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
                ready(m) && !m.podcast_busy && !m.form_busy,
                format!("{:?} {:?}", m.notice, m.error),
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
async fn press(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    id: &str,
) -> anyhow::Result<()> {
    for _ in 0..25 {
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
        if (55.0..750.0).contains(&y) {
            click(h, id, cx)?;
            return Ok(());
        }
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(900.), px(570.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                        px(0.),
                        px(if y > 750. { -130. } else { 130. }),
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
fn pointer(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    id: &str,
    right: bool,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements[id][0];
        let p = gpui::point(px(b[0] + 10.), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        if right {
            w.dispatch_event(
                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                    button: gpui::MouseButton::Right,
                    position: p,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                    button: gpui::MouseButton::Right,
                    position: p,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn layout(h: WindowHandle<TwilightDesktopApp>, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    frame(h, cx).await?;
    let rows = cx.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .iter()
            .filter(|(k, _)| k.starts_with("pod-") || k.starts_with("rp-tab-"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<std::collections::BTreeMap<_, _>>()
    });
    Ok(json!(rows))
}
async fn scroll_content(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    delta: f32,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(px(340.), px(410.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
pub fn run(out: PathBuf) -> anyhow::Result<()> { run_mode(out, false) }
pub fn run_progress(out: PathBuf) -> anyhow::Result<()> { run_mode(out, true) }
fn runtime(root: &std::path::Path) -> anyhow::Result<(Arc<TwilightRuntime>, Arc<twilight_core::tae::Engine>)> {
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(root, None);
    cfg.bundled_plugins_dir = Some(root.join("none"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg)?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.watch_library = false;
        s.smtc_enabled = false;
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
    anyhow::ensure!(route.committed_config.output.as_str() == "bridge-pcm"
        && route.committed_config.device_id == "48000/2", "in-memory route was not committed");
    anyhow::ensure!(engine.playback_info()?.output_info.actual_backend == "bridge-pcm", "in-memory route was not negotiated");
    let mut dsp = rt.app().playback().native().unwrap().dsp.processing();
    if dsp.direct_mode {
        dsp.direct_mode = false;
        rt.app().playback().native().unwrap().dsp.apply_classic_processing(dsp, true)?;
    }
    Ok((rt, engine))
}
fn run_mode(out: PathBuf, progress: bool) -> anyhow::Result<()> {
    fs::create_dir(&out)?;
    let feed = fixture::Feed::start(&out)?;
    let temp = tempfile::tempdir()?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", temp.path());
        std::env::set_var("NO_PROXY", "localhost,127.0.0.1");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let profile = temp.path().to_owned();
    let (rt, engine) = runtime(&profile)?;
    fs::write(out.join("bridge-preflight.json"), serde_json::to_vec_pretty(&json!({
        "committed":rt.app().playback().native().unwrap().router.committed_config(),
        "reported":engine.playback_info()?.output_backend,
        "actual":engine.playback_info()?.output_info.actual_backend,
        "directMode":rt.app().playback().native().unwrap().dsp.processing().direct_mode,
    }))?)?;
    let _ex = tokio::runtime::Runtime::new()?;
    let base = feed.base.clone();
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
            let result = if progress { progress::exercise(cx, rt, engine, base, profile, out).await }
                else { exercise(cx, rt, engine, base, out).await };
            *done.lock().unwrap() = Some(result);
            cx.update(|c| c.quit());
        })
        .detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no podcast receipt"))?
}

async fn exercise(
    cx: &mut AsyncApp,
    rt: Arc<TwilightRuntime>,
    engine: Arc<twilight_core::tae::Engine>,
    base: String,
    out: PathBuf,
) -> anyhow::Result<()> {
    let h = cx.update(|cx| {
        let mut o = main_window_options(cx);
        // Exercise the responsive component below the normal 760px shell minimum in a real HWND.
        o.window_min_size=Some(gpui::size(px(400.),px(500.)));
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
    action(A::SelectTab(RadioPodcastTab::Podcast), cx)?;
    frame(h, cx).await?;
    snap(h, cx, &out, "empty-default")?;
    rt.app()
        .update_settings(|s| s.dark_accent_color = "amber".into())?;
    let settings = rt.app().settings().snapshot();
    cx.update(|cx| {
        cx.update_global::<twilight_ui::ActiveThemeState, _>(|theme, _| {
            theme.set_preference_accents(Some([
                settings.light_accent_color,
                settings.dark_accent_color,
            ]))
        })
    });
    frame(h, cx).await?;
    snap(h, cx, &out, "empty")?;
    // No radio-only HTTP permission is needed to subscribe to an explicit loopback feed.
    action(A::UpdateFeedUrl(format!("{base}/feed.xml")), cx)?;
    press(h, cx, "pod-subscribe").await?;
    wait(h, cx, |m| m.subscriptions.len() == 1).await?;
    let sub = h.update(cx, |v, _, _| {
        v.shared.lock().unwrap().radio_podcast.subscriptions[0].clone()
    })?;
    let id = sub.id;
    action(A::SelectPodcast(id.clone()), cx)?;
    let r = rt.clone();
    let sid = id.clone();
    cx.background_executor()
        .spawn(async move {
            tokio::runtime::Runtime::new()?.block_on(async {
                r.podcasts()
                    .set_episode_progress(&sid, "middle", 7., false)
                    .await?;
                r.podcasts()
                    .set_episode_progress(&sid, "last", 31., true)
                    .await?;
                Ok::<_, anyhow::Error>(())
            })
        })
        .await?;
    press(h, cx, "pod-ref-one").await?;
    wait(h, cx, |m| {
        m.subscriptions
            .iter()
            .flat_map(|s| &s.episodes)
            .any(|e| e.guid == "middle" && e.progress_sec == 7.)
    })
    .await?;
    let ids = h.update(cx, |v, _, _| {
        v.shared.lock().unwrap().radio_podcast.subscriptions[0]
            .episodes
            .iter()
            .map(|e| e.guid.clone())
            .collect::<Vec<_>>()
    })?;
    let i = |key: &str| ids.iter().position(|g| g == key).unwrap();
    let middle = i("middle");
    anyhow::ensure!(
        middle > 0 && ids[middle + 1] == "last",
        "fixture display ordering {ids:?}"
    );
    snap(h, cx, &out, "subscribed")?;
    let wide = layout(h, cx).await?;
    pointer(h, cx, "pod-play-1", false)?;
    frame(h, cx).await?;
    snap(h, cx, &out, "hover")?;
    pointer(h, cx, "pod-row-1", true)?;
    frame(h, cx).await?;
    press(h, cx, "pod-rate-2").await?;
    wait(h, cx, |m| m.playback_rate == 1.25).await?;
    pointer(h, cx, "pod-row-1", true)?;
    frame(h, cx).await?;
    cx.background_executor()
        .spawn(async move { super::settings_navigation_probe::size_hidden(raw, 620, 840) })
        .await?;
    let narrow = layout(h, cx).await?;
    snap(h, cx, &out, "narrow")?;
    anyhow::ensure!(
        narrow["pod-subscribe"][0][1].as_f64() < narrow["pod-refresh-all"][0][1].as_f64(),
        "narrow form did not stack: {narrow}"
    );
    anyhow::ensure!(
        narrow["pod-ref-one"][0][1].as_f64() > narrow["pod-open-0"][0][1].as_f64(),
        "narrow selected panel must follow subscriptions"
    );
    scroll_content(h, cx, -560.).await?;
    snap(h, cx, &out, "narrow-episodes")?;
    cx.background_executor()
        .spawn(async move { super::settings_navigation_probe::size_hidden(raw, 1300, 840) })
        .await?;
    scroll_content(h, cx, 2000.).await?;
    press(h, cx, &format!("pod-play-{middle}")).await?;
    wait(h, cx, |m| {
        m.active_episode_guid.as_deref() == Some("middle")
    })
    .await?;
    let first = receipt(&rt)?;
    fs::write(out.join("first.json"), serde_json::to_vec_pretty(&first)?)?;
    let prefix = format!("podcast:{id}:");
    let canonical = ids
        .iter()
        .map(|g| format!("{prefix}{g}"))
        .collect::<Vec<_>>();
    anyhow::ensure!(
        first["ids"] == json!(canonical)
            && first["current"] == format!("{prefix}middle")
            && first["next"] == format!("{prefix}last"),
        "wrong queue: {first}"
    );
    anyhow::ensure!(
        first["engine"]["rate"] == 1.25
            && first["engine"]["position"]
                .as_f64()
                .is_some_and(|p| p >= 7. && p < 13.)
            && first["engine"]["source"]
                .as_str()
                .unwrap_or("")
                .ends_with("/middle.wav"),
        "bad native start: {first}"
    );
    snap(h, cx, &out, "middle-playing")?;
    // Drive the same playback coordinator heartbeat that the desktop session owns in production.
    let timeout = Instant::now() + Duration::from_secs(14);
    let (mut pcm_frames, mut pcm_bytes) = (0u64, 0u64);
    let persisted = loop {
        for _ in 0..8 {
            let packet = engine.pull_bridge_audio(2048)?;
            let info = packet.info.pcm;
            anyhow::ensure!(
                info.sample_rate == 48000
                    && info.channels == 2
                    && packet.bytes.len() == packet.info.bytes as usize,
                "unexpected Bridge format or size"
            );
            if info.playing != 0 && !packet.bytes.is_empty() {
                pcm_frames += u64::from(info.frames);
                pcm_bytes += packet.bytes.len() as u64;
            }
        }
        let wall = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as i64;
        rt.app().playback().tick(wall)?;
        let r = rt.clone();
        let sid = id.clone();
        let val = cx
            .background_executor()
            .spawn(async move {
                tokio::runtime::Runtime::new()
                    .unwrap()
                    .block_on(r.podcasts().list_subscriptions())
                    .unwrap()
                    .into_iter()
                    .find(|s| s.id == sid)
                    .unwrap()
                    .episodes
                    .into_iter()
                    .find(|e| e.guid == "middle")
                    .unwrap()
                    .progress_secs
            })
            .await;
        if val >= 11. && engine.playback_info()?.position >= 10. && pcm_frames >= 96000 {
            break val;
        }
        anyhow::ensure!(
            Instant::now() < timeout,
            "progress did not persist: {val}, {:?}",
            engine.playback_info()?.position
        );
        frame(h, cx).await?;
    };
    let r = rt.clone();
    let sid = id.clone();
    let order = ids.clone();
    let invalid = cx
        .background_executor()
        .spawn(async move {
            tokio::runtime::Runtime::new()?.block_on(async {
                let mut entries = Vec::new();
                for (kind, sub, guids, guid) in [
                    (
                        "changed subscription",
                        "not-the-selected-subscription",
                        order.clone(),
                        "middle",
                    ),
                    ("stale episode", &sid, vec!["stale".to_owned()], "stale"),
                    (
                        "duplicate GUID",
                        &sid,
                        vec!["middle".to_owned(), "middle".to_owned()],
                        "middle",
                    ),
                    (
                        "missing selection",
                        &sid,
                        vec!["first".to_owned()],
                        "middle",
                    ),
                ] {
                    let err = r
                        .play_podcast_page(sub, &guids, guid)
                        .await
                        .expect_err("invalid episode collection was accepted");
                    entries.push(json!({"case":kind,"error":err.to_string()}));
                }
                Ok::<_, anyhow::Error>(entries)
            })
        })
        .await?;
    wait(h,cx,|m|m.subscriptions.iter().flat_map(|s|&s.episodes).any(|e|e.guid=="middle"&&e.progress_sec>=11.)).await?;
    snap(h,cx,&out,"progress")?;
    let before_reject = receipt(&rt)?;
    anyhow::ensure!(
        before_reject["queue"] == first["queue"] && before_reject["ids"] == first["ids"],
        "invalid selection affected the live queue"
    );
    press(h, cx, &format!("pod-play-{}", i("broken"))).await?;
    wait(h, cx, |m| m.error.is_some()).await?;
    let reject = receipt(&rt)?;
    anyhow::ensure!(
        before_reject["queue"] == reject["queue"]
            && reject["current"] == format!("{prefix}middle")
            && reject["engine"]["source"] == first["engine"]["source"]
            && reject["engine"]["rate"] == 1.25
            && before_reject["next"] == reject["next"]
            && reject["engine"]["state"] == "playing"
            && (before_reject["engine"]["position"].as_f64().unwrap()
                - reject["engine"]["position"].as_f64().unwrap())
            .abs()
                < 4.,
        "failed source displaced prior queue: {reject}"
    );
    snap(h, cx, &out, "decoder-rejected")?;
    rt.app().playback().next(true)?;
    let next = receipt(&rt)?;
    anyhow::ensure!(
        next["current"] == format!("{prefix}last")
            && next["engine"]["source"]
                .as_str()
                .unwrap_or("")
                .ends_with("/last.wav")
    );
    press(h, cx, &format!("pod-play-{}", i("last"))).await?;
    wait(h, cx, |m| {
        m.active_episode_guid.as_deref() == Some("last") && m.error.is_none()
    })
    .await?;
    let end = receipt(&rt)?;
    anyhow::ensure!(
        end["engine"]["position"].as_f64().unwrap_or(99.) < 4.,
        "completed episode resumed: {end}"
    );
    rt.app().playback().pause()?;
    press(h, cx, "pod-unsub-0").await?;
    wait(h, cx, |m| {
        m.subscriptions.is_empty() && m.undo_token.is_some()
    })
    .await?;
    snap(h, cx, &out, "unsubscribed")?;
    let undo = h.update(cx, |v, _, _| {
        v.shared
            .lock()
            .unwrap()
            .radio_podcast
            .undo_token
            .clone()
            .unwrap()
    })?;
    h.update(cx, |v, _, cx| {
        v.navigate_to_page("allSongs", cx);
        v.toggle_task_archive(cx);
    })?;
    frame(h, cx).await?;
    snap(h, cx, &out, "notice-away")?;
    press(h, cx, "tc-notice-0-action").await?;
    wait(h, cx, |m| m.subscriptions.len() == 1).await?;
    let restored = h.update(cx, |v, _, _| {
        v.shared.lock().unwrap().radio_podcast.subscriptions[0].clone()
    })?;
    anyhow::ensure!(
        restored.id == id
            && restored
                .episodes
                .iter()
                .any(|e| e.guid == "middle" && e.progress_sec >= 11.)
    );
    let r = rt.clone();
    let duplicate = cx
        .background_executor()
        .spawn(async move {
            tokio::runtime::Runtime::new()?.block_on(async {
                let err = r
                    .podcasts()
                    .restore_subscription(&undo)
                    .await
                    .expect_err("a consumed undo restored again");
                anyhow::ensure!(r.podcasts().list_subscriptions().await?.len() == 1);
                Ok::<_, anyhow::Error>(format!("{:?}", err.source_code()))
            })
        })
        .await?;
    let stayed = h.update(cx, |v, _, _| {
        v.shared.lock().unwrap().active_page_id.clone()
    })?;
    anyhow::ensure!(stayed == "allSongs", "notice action navigated to {stayed}");
    snap(h, cx, &out, "notice-restored")?;
    h.update(cx, |v, _, cx| {
        v.toggle_task_archive(cx);
        v.navigate_to_page("radio", cx);
        v.handle_radio_action(A::SelectTab(RadioPodcastTab::Podcast), cx);
    })?;
    frame(h, cx).await?;
    snap(h, cx, &out, "restored-unselected")?;
    press(h, cx, "pod-open-0").await?;
    frame(h, cx).await?;
    snap(h, cx, &out, "restored")?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"subscription":id,"displayed":ids,"layout":{"wide":wide,"narrow":narrow},"undoPage":stayed,"consumedUndo":duplicate,"initial":first,"invalidSelections":invalid,"pcm":{"playedFrames":pcm_frames,"bytes":pcm_bytes,"rate":48000,"channels":2},"progress":persisted,"beforeReject":before_reject,"afterReject":reject,"next":next,"nearEnd":end,"restored":restored}),
        )?,
    )?;
    Ok::<_, anyhow::Error>(())
}
