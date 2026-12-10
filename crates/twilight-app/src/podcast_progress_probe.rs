//! A real native decoder/Bridge session, paused through the visible control's local
//! event path, then closed and reopened against the same durable podcast document.
use super::*;
use twilight_core::PlaybackTransportState;

async fn open(rt: Arc<TwilightRuntime>, cx: &mut AsyncApp) -> anyhow::Result<WindowHandle<TwilightDesktopApp>> {
    let h = cx.update(|cx| {
        SessionContext::new(Some(rt), None, Default::default()).publish(cx);
        let mut options = main_window_options(cx);
        options.show = false;
        options.focus = false;
        cx.open_window_sync(options, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
    })?;
    let raw = h.update(cx, |_, w, _| {
        hidden(w)?;
        Ok::<_, anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)
    })??;
    cx.background_executor().spawn(async move {
        super::super::settings_navigation_probe::size_hidden(raw, 1300, 840)
    }).await?;
    h.update(cx, |v, _, cx| {
        v.navigate_to_page("radio", cx);
        v.handle_radio_action(A::SelectTab(RadioPodcastTab::Podcast), cx);
    })?;
    frame(h, cx).await?;
    Ok(h)
}

async fn saved(rt: Arc<TwilightRuntime>, cx: &mut AsyncApp) -> anyhow::Result<f64> {
    cx.update(|cx| gpui_tokio::Tokio::spawn(cx, async move {
        rt.flush_podcast_progress().await?;
        let value = rt.podcasts().list_subscriptions().await?.into_iter()
            .flat_map(|s| s.episodes).find(|e| e.guid == "middle")
            .ok_or_else(|| anyhow::anyhow!("saved middle episode missing"))?.progress_secs;
        Ok::<_, anyhow::Error>(value)
    })).await?
}

async fn select_subscription(h: WindowHandle<TwilightDesktopApp>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let id = h.update(cx, |v, _, _| v.shared.lock().unwrap().radio_podcast.subscriptions[0].id.clone())?;
    press(h, cx, "pod-open-0").await?;
    wait(h, cx, |m| m.selected_podcast_id.as_deref() == Some(id.as_str())).await?;
    // Selection changes shared state before the next render consumes it.
    frame(h, cx).await?;
    let visible_rows = cx.update(|cx| cx.global::<twilight_ui::audit::NativeUiAudit>()
        .elements.get("pod-row-1").is_some_and(|rows| !rows.is_empty()));
    anyhow::ensure!(visible_rows, "selected podcast episode rows were not rendered");
    Ok(())
}

async fn pause(h: WindowHandle<TwilightDesktopApp>, rt: &TwilightRuntime, cx: &mut AsyncApp) -> anyhow::Result<()> {
    frame(h, cx).await?;
    click(h, "pb-play-pause", cx)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while rt.app().playback().snapshot().clock.state != PlaybackTransportState::Paused {
        anyhow::ensure!(Instant::now() < deadline, "play control did not pause");
        frame(h, cx).await?;
    }
    Ok(())
}

async fn play_row(h: WindowHandle<TwilightDesktopApp>, rt: &TwilightRuntime, index: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let previous_queue = rt.app().playback().snapshot().window.map(|w| w.queue.id);
    press(h, cx, &format!("pod-play-{index}")).await?;
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        // Row clicks are dispatched through the app action queue. An already selected
        // GUID is not an acknowledgement that this new asynchronous request completed.
        frame(h, cx).await?;
        let state = rt.app().playback().snapshot();
        let committed = state.window.as_ref().is_some_and(|w| {
            Some(&w.queue.id) != previous_queue.as_ref()
                && w.current.as_ref().is_some_and(|e| e.track_id.ends_with(":middle"))
        }) && state.clock.state == PlaybackTransportState::Playing;
        let ready = h.update(cx, |v, _, _| {
            let shared = v.shared.lock().unwrap();
            let page = &shared.radio_podcast;
            !page.podcast_busy && page.error.is_none()
                && page.active_episode_guid.as_deref() == Some("middle")
        })?;
        if committed && ready { return Ok(()); }
        anyhow::ensure!(Instant::now() < deadline, "episode click never committed a new playing queue");
    }
}

async fn close(h: WindowHandle<TwilightDesktopApp>, rt: Arc<TwilightRuntime>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    // Flush while the last active sample is still owned, as desktop shutdown does.
    cx.update(|cx| gpui_tokio::Tokio::spawn(cx, async move { rt.shutdown_async().await })).await??;
    h.update(cx, |v, w, _| { v.runtime = None; w.remove_window(); })?;
    cx.update(|cx| SessionContext::new(None, None, Default::default()).publish(cx));
    Ok(())
}

pub(super) async fn exercise(
    cx: &mut AsyncApp, rt: Arc<TwilightRuntime>, engine: Arc<twilight_core::tae::Engine>,
    base: String, profile: PathBuf, out: PathBuf,
) -> anyhow::Result<()> {
    let h = open(rt.clone(), cx).await?;
    h.update(cx, |v, _, cx| v.handle_radio_action(A::UpdateFeedUrl(format!("{base}/feed.xml")), cx))?;
    press(h, cx, "pod-subscribe").await?;
    wait(h, cx, |m| m.subscriptions.len() == 1).await?;
    select_subscription(h, cx).await?;
    let (id, ids) = h.update(cx, |v, _, _| {
        let shared = v.shared.lock().unwrap();
        let sub = &shared.radio_podcast.subscriptions[0];
        (sub.id.clone(), sub.episodes.iter().map(|e| e.guid.clone()).collect::<Vec<_>>())
    })?;
    let middle = ids.iter().position(|g| g == "middle").unwrap();
    play_row(h, &rt, middle, cx).await?;
    rt.app().playback().seek(10.2)?;
    let until = Instant::now() + Duration::from_secs(5);
    let mut frames = 0u64;
    while frames < 24_000 {
        let packet = engine.pull_bridge_audio(2048)?;
        anyhow::ensure!(packet.info.pcm.sample_rate == 48000 && packet.info.pcm.channels == 2,
            "Bridge route changed");
        frames += u64::from(packet.info.pcm.frames);
        let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
        rt.app().playback().tick(wall)?;
        anyhow::ensure!(Instant::now() < until, "PCM did not advance");
        frame(h, cx).await?;
    }
    rt.app().playback().seek(12.2)?;
    pause(h, &rt, cx).await?;
    let paused = receipt(&rt)?;
    let paused_position = paused["clock"]["position"].as_f64().unwrap();
    let persisted = saved(rt.clone(), cx).await?;
    anyhow::ensure!(persisted == paused_position.floor() && persisted >= 12.,
        "pause did not save final sample: clock {paused_position}, disk {persisted}");
    wait(h, cx, |m| m.subscriptions.iter().flat_map(|s| &s.episodes)
        .any(|e| e.guid == "middle" && e.progress_sec == persisted)).await?;
    snap(h, cx, &out, "paused-progress")?;
    close(h, rt.clone(), cx).await?;
    drop(rt);
    drop(engine);

    let (rt, engine) = runtime(&profile)?;
    let h = open(rt.clone(), cx).await?;
    wait(h, cx, |m| m.subscriptions.len() == 1).await?;
    select_subscription(h, cx).await?;
    wait(h, cx, |m| m.subscriptions.iter().flat_map(|s| &s.episodes)
        .any(|e| e.guid == "middle" && e.progress_sec == persisted)).await?;
    snap(h, cx, &out, "reopened-progress")?;
    play_row(h, &rt, middle, cx).await?;
    let resumed = receipt(&rt)?;
    let position = resumed["engine"]["position"].as_f64().unwrap();
    anyhow::ensure!(position >= persisted && position < persisted + 3.,
        "selected episode failed to resume: {resumed}");
    snap(h, cx, &out, "resumed")?;
    rt.app().playback().seek(19.2)?;
    rt.app().playback().stop()?;
    let stopped = saved(rt.clone(), cx).await?;
    anyhow::ensure!(stopped == 19., "Stop overwrote progress with reset zero: {stopped}");
    frame(h, cx).await?;
    snap(h, cx, &out, "stopped-progress")?;
    // A shutdown while playing has no preceding pause event to perform its final write.
    play_row(h, &rt, middle, cx).await?;
    rt.app().playback().seek(23.2)?;
    let before_close = receipt(&rt)?;
    anyhow::ensure!(before_close["clock"]["state"] == "playing"
        && before_close["engine"]["state"] == "playing"
        && before_close["engine"]["position"].as_f64().is_some_and(|p| (23.0..24.0).contains(&p)),
        "playing exit requires the engine to acknowledge 23 seconds: {before_close}");
    fs::write(out.join("before-playing-exit.json"), serde_json::to_vec_pretty(&before_close)?)?;
    close(h, rt.clone(), cx).await?;
    drop(rt);
    drop(engine);

    let (rt, _) = runtime(&profile)?;
    let h = open(rt.clone(), cx).await?;
    wait(h, cx, |m| m.subscriptions.len() == 1).await?;
    select_subscription(h, cx).await?;
    let quit_progress = h.update(cx, |v, _, _| v.shared.lock().unwrap().radio_podcast.subscriptions[0]
        .episodes.iter().find(|e| e.guid == "middle").unwrap().progress_sec)?;
    anyhow::ensure!(quit_progress >= 23. && quit_progress <= 24., "shutdown lost final sample: {quit_progress}");
    snap(h, cx, &out, "reopened-after-playing-exit")?;
    fs::write(out.join("receipt.json"), serde_json::to_vec_pretty(&json!({
        "hidden":true,"output":"bridge-pcm","subscription":id,"displayed":ids,"pcmFrames":frames,
        "paused":paused,"pausedPersisted":persisted,"resumed":resumed,"stopPersisted":stopped,
        "beforePlayingExit":before_close,"reopenedAfterPlayingExit":quit_progress,
        "states":["paused-progress","reopened-progress","resumed","stopped-progress","reopened-after-playing-exit"]
    }))?)?;
    close(h, rt, cx).await?;
    Ok(())
}
