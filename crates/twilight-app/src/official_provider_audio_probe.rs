#[path = "search_probe_input.rs"] mod search_input;
use super::*;
use std::path::Path;

/// The UI, original plugin, managed reader, decoder, and Bridge all participate.
pub(super) async fn exercise(
    h: WindowHandle<TwilightDesktopApp>,
    cx: &mut AsyncApp,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    source: &str,
    plugin: &str,
) -> anyhow::Result<()> {
    if source == "qq" {
        let before = rt.app().playback().snapshot().window.map(|w|(w.queue.id,w.current.map(|e|e.entry_id)));
        search_input::activate_song(h, 0, cx)?;
        let until=Instant::now()+Duration::from_secs(12);
        loop {
            frame(h,cx).await?;
            let denied=h.update(cx,|a,_,_|a.shared.lock().unwrap().streaming.search_status.action_error.as_ref().is_some_and(|s|s.contains("登录")))?;
            if denied {break}
            anyhow::ensure!(Instant::now()<until,"QQ should require an account for playback");
        }
        anyhow::ensure!(before == rt.app().playback().snapshot().window.map(|w|(w.queue.id,w.current.map(|e|e.entry_id))),"denied playback replaced queue or selected occurrence");
        snap(h,cx,out,"playback-needs-account")?;
        rt.plugin_manager().settings_repository().set(plugin,"native-device",
            twilight_core::twilight_plugins::runtime::official_bili_fixture::qq_test_device(),false)?;
        rt.plugin_manager().settings_repository().set(
            plugin,
            "auth",
            serde_json::json!({"credential":{"musicid":"90000001","musickey":"offline-only"}}),
            false,
        )?;
    }
    let row = h
        .update(cx, |app, _, _| {
            let state = app.shared.lock().unwrap();
            let track = state.streaming.search_tracks.first()?;
            Some((track.id.clone(), track.title.clone()))
        })?
        .ok_or_else(|| anyhow::anyhow!("provider result is missing"))?;
    let keys: Vec<String> = serde_json::from_str(&row.0)?;
    let visible_id = keys
        .get(2)
        .ok_or_else(|| anyhow::anyhow!("not an addressable search row"))?;
    let pb = rt.app().playback();
    let native = pb
        .native()
        .ok_or_else(|| anyhow::anyhow!("no native decoder"))?;
    anyhow::ensure!(native.router.committed_config().output.as_str() == "bridge-pcm");
    pb.set_volume(0.75)?;
    let before = pb
        .snapshot()
        .window
        .and_then(|w| w.current.map(|e| e.entry_id));
    search_input::activate_song(h, 0, cx)?;
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut samples = Vec::<f32>::new();
    let mut peak_before_gate = 0.0f32;
    let mut pulls = 0;
    let frequency;
    let (entry, rate, channels) = loop {
        cx.background_executor().timer(Duration::from_millis(8)).await;
        let selection = pb.snapshot().window.and_then(|w| w.current);
        if let Some(e) = selection
            && Some(&e.entry_id) != before.as_ref()
        {
            let track: serde_json::Value =
                serde_json::from_str(e.snapshot_json.as_deref().unwrap_or("null"))?;
            anyhow::ensure!(
                track["source"] == source
                    && track["title"] == row.1
                    && (e.track_id == *visible_id || track["id"] == *visible_id),
                "selected row {visible_id} did not start the expected source: {} / {}",
                e.track_id,
                track["source"]
            );
            anyhow::ensure!(track["nativeProviderAudio"]["providerId"] == source && track.get("streamUrl").is_none() && track.get("headers").is_none(), "queue persisted a transient provider URL or lost its recording binding");
            let mut format = None;
            for _ in 0..8 {
                let Some(p) = native.engine.pull_bridge_pcm_timeline(2048, 2, 16384)? else {
                    break;
                };
                let rate = p.pcm_info.sample_rate;
                let channels = p.pcm_info.channels;
                pulls += 1;
                peak_before_gate = p.pcm_samples.iter().copied().map(f32::abs).fold(peak_before_gate, f32::max);
                if channels == 0 || p.pcm_samples.is_empty() {
                    break;
                }
                if p.pcm_samples.iter().any(|s| s.abs() > 0.002) {
                    samples.extend(p.pcm_samples.iter().step_by(channels as usize).copied());
                    format = Some((rate, channels));
                }
                if samples.len() >= 4096 {
                    break;
                }
            }
            if let Some((rate, channels)) = format
                && samples.len() >= 2048
            {
                let start = samples.iter().position(|s| s.abs() > 0.002).unwrap_or(0);
                let wave = &samples[start..];
                let mut crossings = wave.windows(2).enumerate().filter_map(|(n,x)| (x[0] <= 0. && x[1] > 0.).then_some(n));
                let first = crossings.next().ok_or_else(||anyhow::anyhow!("audio has no rising crossing"))?;
                let (periods,last) = crossings.fold((0,first),|(count,_),n|(count+1,n));
                anyhow::ensure!(periods>=8,"signal too short to establish frequency");
                frequency = periods as f32 * rate as f32 / (last-first) as f32;
                break (e, rate, channels);
            }
        }
        if Instant::now() > deadline {
            let diag = h.update(cx, |a, _, _| {
                let st = a.shared.lock().unwrap();
                let s = &st.streaming.search_status;
                serde_json::json!({"error":s.action_error,"notice":s.notice,"busy":s.busy,"searchError":st.streaming.search_error,"warnings":s.warnings})
            })?;
            let snap = pb.snapshot();
            let e = native.engine.playback_info()?;
            let evidence = serde_json::json!({"ui":diag,"state":format!("{:?}",snap.clock.state),
                "selected":snap.window.and_then(|w|w.current).map(|e|e.track_id),
                "engine":e.state,"codec":e.codec,"position":e.position,"duration":e.duration,
                "backend":e.output_info.actual_backend,"pulls":pulls,"peak":peak_before_gate});
            std::fs::write(out.join("playback-failure.json"),serde_json::to_vec_pretty(&evidence)?)?;
            anyhow::bail!("{source}: no decoded signal: {evidence}");
        }
    };
    let expected = match source {
        "bili" => 330.,
        "qq" => 440.,
        "kugou" => 550.,
        "ytm" => 660.,
        _ => unreachable!(),
    };
    anyhow::ensure!(
        rate == 48000 && channels == 2 && (frequency - expected).abs() < 3.,
        "{source} expected {expected}Hz, received {frequency:.1}Hz @ {rate}/{channels}"
    );
    let peak = samples.iter().copied().map(f32::abs).fold(0., f32::max);
    pb.pause()?;
    // Match the Electron oracle's resting row instead of photographing hover-only controls.
    cx.update_window(h.into(),|_,w,cx|{
        hidden(w)?;
        w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {position:gpui::point(px(50.),px(400.)),..Default::default()}),cx);
        Ok::<_,anyhow::Error>(())
    })??;
    frame(h, cx).await?;
    anyhow::ensure!((pb.snapshot().clock.duration-1.0).abs()<0.005,"selected provider row lost its one-second duration in the play bar");
    snap(h, cx, out, "decoded-selection")?;
    std::fs::write(
        out.join("native-playback.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"provider":source,"package":plugin,"visibleTrack":visible_id,"track":entry.track_id,"occurrence":entry.entry_id,"display":row.1,"output":"bridge-pcm","rate":rate,"channels":channels,"decodedFrames":samples.len(),"peak":peak,"clockDuration":pb.snapshot().clock.duration,"decoderDuration":native.engine.playback_info()?.duration,"expectedHz":expected,"measuredHz":frequency,"paused":pb.snapshot().clock.state==twilight_core::PlaybackTransportState::Paused}),
        )?,
    )?;
    if std::env::var_os("TWILIGHT_GPUI_SOURCE_LYRICS").is_some() && matches!(source,"qq"|"ytm") {
        click(h,"pb-cover",cx)?;
        let until=Instant::now()+Duration::from_secs(18);
        loop {
            frame(h,cx).await?;
            let lines=h.update(cx,|a,_,c|a.playing_music.read(c).model.lines.iter().map(|l|serde_json::json!({"text":l.text,"translation":l.translation,"time":l.start_sec})).collect::<Vec<_>>())?;
            let expected=if source=="qq"{"檐下有人等雨停"}else{"潮汐写在沙面"};
            if lines.iter().any(|l|l["text"].as_str().is_some_and(|t|t.contains(expected))){
                if source=="qq"{anyhow::ensure!(lines.iter().any(|l|l["translation"]=="Waiting for the rain"),"QQ translated layer missing: {lines:?}");}
                std::fs::write(out.join("lyrics-projection.json"),serde_json::to_vec_pretty(&serde_json::json!({"track":entry.track_id,"lines":lines}))?)?;
                snap(h,cx,out,"playing-lyrics")?; h.update(cx,|a,_,c|a.set_playing_page_open(false,c))?;
                break;
            }
            anyhow::ensure!(Instant::now()<until,"selected {source} native lyrics did not appear: {lines:?}");
        }
    }
    Ok(())
}

/// Both original providers deliberately return the same title. The visible source picker,
/// selected recording and decoder tone must move together; a denied switch must not move audio.
pub(super) async fn switch_sources(h:WindowHandle<TwilightDesktopApp>,cx:&mut AsyncApp,rt:&Arc<TwilightRuntime>,out:&Path)->anyhow::Result<()>{
    let receipt=|dir:&Path| -> anyhow::Result<serde_json::Value> {Ok(serde_json::from_slice(&std::fs::read(dir.join("native-playback.json"))?)?)};
    let first=receipt(out)?;
    let mut sequence=vec![first.clone()];
    for (source,package) in [("qq","com.twilightecho.provider.qqmusic"),("ytm","com.twilightecho.provider.ytmusic")] {
        click(h,"search-source-trigger",cx)?;
        frame(h,cx).await?;
        let index=h.update(cx,|a,_,_|a.shared.lock().unwrap().streaming.search_status.sources.iter().position(|(id,_)|id==source))?.ok_or_else(||anyhow::anyhow!("source missing from live picker"))?;
        click(h,&format!("search-source-opt-{index}"),cx)?;
        let until=Instant::now()+Duration::from_secs(15);
        loop {
            frame(h,cx).await?;
            let ready=h.update(cx,|a,_,_|{
                let st=a.shared.lock().unwrap();let m=&st.streaming;
                m.search_source_filter==source && !m.search_loading && m.search_tracks.first().is_some_and(|t|serde_json::from_str::<Vec<String>>(&t.id).ok().is_some_and(|k|k.get(2).is_some_and(|id|id.starts_with(&format!("{source}:")))))
            })?;
            if ready{break} anyhow::ensure!(Instant::now()<until,"source change did not show {source} recordings");
        }
        let folder=out.join(format!("switch-{source}"));std::fs::create_dir(&folder)?;
        exercise(h,cx,rt,&folder,source,package).await?;
        let current=receipt(&folder)?;
        anyhow::ensure!(current["provider"]==source && current["display"]==first["display"]);
        sequence.push(current);
    }
    anyhow::ensure!(sequence[0]["track"]==sequence[2]["track"] && sequence[1]["track"]!=sequence[0]["track"] && sequence[0]["occurrence"]!=sequence[2]["occurrence"]);
    std::fs::write(out.join("source-switch.json"),serde_json::to_vec_pretty(&sequence)?)?;
    Ok(())
}
