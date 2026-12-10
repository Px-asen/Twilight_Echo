//! Cold-start an isolated copy of the historical search-snapshot format in separate processes.
use super::*;
use serde_json::{Value, json};
use std::{path::Path, process::Command};
use twilight_core::{
    PlaybackOrderMode, PlaybackResumeMode,
    playback::PlaybackTransportState as State,
    twilight_db::{library, queue},
};
const B: &str = "com.twilightecho.provider.bilibili";
const Y: &str = "com.twilightecho.provider.ytmusic";
const BI: &str = "bili:BV1xx411c7XZ:701";
const YI: &str = "ytm:offline1234";
const LOCAL: &str = "legacy-tone";
type H = WindowHandle<TwilightDesktopApp>;
fn copy_profile(src: &Path, dst: &Path) -> anyhow::Result<()> {
    fs::create_dir(dst)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let dest = dst.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_profile(&e.path(), &dest)?;
        } else if e.file_type()?.is_file() {
            fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}
fn capture_rows(rt: &TwilightRuntime) -> anyhow::Result<Value> {
    let w = rt
        .app()
        .playback()
        .snapshot()
        .window
        .ok_or_else(|| anyhow::anyhow!("no durable queue"))?;
    let rows = queue::read_queue_page(rt.app().db(), &w.queue.id, 0, 16)?
        .items
        .into_iter()
        .map(|e| json!([e.entry_id, e.track_id, e.position, e.original_position]))
        .collect::<Vec<_>>();
    Ok(
        json!({"queue":w.queue.id,"revision":w.queue.revision,"index":w.queue.index,"current":w.current.map(|e|e.entry_id),"rows":rows}),
    )
}
fn auth(rt: &TwilightRuntime) -> anyhow::Result<()> {
    rt.plugin_manager().settings_repository().set(
        B,
        "auth",
        json!({"cookie":"fixture=offline; buvid3=offline"}),
        false,
    )?;
    Ok(())
}
fn wave(out: &Path) -> anyhow::Result<()> {
    use std::io::Write;
    let samples = 48000 * 4;
    let mut f = fs::File::create(out)?;
    f.write_all(b"RIFF")?;
    f.write_all(&(36u32 + samples * 2).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    for v in [1u16, 1] {
        f.write_all(&v.to_le_bytes())?;
    }
    for v in [48000u32, 96000] {
        f.write_all(&v.to_le_bytes())?;
    }
    for v in [2u16, 16] {
        f.write_all(&v.to_le_bytes())?;
    }
    f.write_all(b"data")?;
    f.write_all(&(samples * 2).to_le_bytes())?;
    let mut data = Vec::with_capacity(samples as usize * 2);
    for n in 0..samples {
        data.extend_from_slice(
            &(((n as f32 * std::f32::consts::TAU * 220. / 48000.).sin() * 3100.).round() as i16)
                .to_le_bytes(),
        );
    }
    f.write_all(&data)?;
    Ok(())
}
async fn old_search(
    rt: &TwilightRuntime,
    p: &str,
    plugin: &str,
    expected: &str,
) -> anyhow::Result<queue::QueueInsertItem> {
    let pm = rt.plugin_manager();
    let found = pm
        .invoke_provider(
            plugin,
            p,
            "searchSongs",
            &[json!("月光"), json!(20), json!(0)],
            None,
        )
        .await?;
    let mut dto = found["items"]
        .as_array()
        .or(found.as_array())
        .and_then(|a| a.iter().find(|t| t["id"] == expected))
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("old search did not find {expected}"))?;
    let reply = pm
        .invoke_provider(
            plugin,
            p,
            "getPlaybackUrl",
            &[
                dto.clone(),
                json!({"quality":"standard","_twilightSourceIdentity":true}),
            ],
            None,
        )
        .await?;
    let url = reply["streamUrl"]
        .as_str()
        .or(reply["url"].as_str())
        .or(reply.as_str())
        .ok_or_else(|| anyhow::anyhow!("historical locator missing"))?;
    anyhow::ensure!(
        url.starts_with("twilight-provider-media:")
            && dto["source"] == p
            && dto["filePath"] == expected
    );
    // This is the pre-fix writer contract. The grant is genuinely issued by the old package and
    // deliberately never logged; it cannot survive the seed process. No nativeProviderAudio.
    dto["streamUrl"] = json!(url);
    dto["playlistSourceSnapshot"] = true.into();
    Ok(queue::QueueInsertItem {
        track_id: expected.into(),
        snapshot_json: Some(dto.to_string()),
    })
}
async fn seed(rt: &TwilightRuntime, out: &Path) -> anyhow::Result<()> {
    rt.choose_metadata_setup(false).await?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.watch_library = false;
        s.smtc_enabled = false;
        s.online_lyrics_fallback = false;
        s.streaming_active_provider = "ytm".into();
        s.playback_resume_mode = PlaybackResumeMode::TrackAndPosition;
        s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
    })?;
    auth(rt)?;
    let b = old_search(rt, "bili", B, BI).await?;
    let y = old_search(rt, "ytm", Y, YI).await?;
    let local = out.join("authorized-tone.wav");
    wave(&local)?;
    library::upsert_tracks(
        rt.app().db(),
        &[library::TrackInput {
            id: LOCAL.into(),
            source: "local".into(),
            title: "月光练习曲 - 第一乐章".into(),
            artist: "回声实验室".into(),
            duration: 4.,
            codec: "WAV".into(),
            file_path: local.to_string_lossy().into(),
            ..Default::default()
        }],
    )?;
    rt.app().playback().load_tracks(
        &[
            b.clone(),
            queue::QueueInsertItem {
                track_id: LOCAL.into(),
                snapshot_json: None,
            },
            b,
            y,
        ],
        2,
        PlaybackOrderMode::ListLoop,
        "search",
        false,
    )?;
    rt.app().playback().seek(0.25)?;
    rt.app()
        .playback()
        .save_playback_session(PlaybackResumeMode::TrackAndPosition)?;
    rt.plugin_manager()
        .settings_repository()
        .delete(B, "auth")?;
    fs::write(
        out.join("old-queue.json"),
        serde_json::to_vec_pretty(&capture_rows(rt)?)?,
    )?;
    Ok(())
}
fn open(
    profile: &Path,
    native: bool,
    late_attach: bool,
    original: Option<&Path>,
    io: &tokio::runtime::Runtime,
) -> anyhow::Result<Arc<TwilightRuntime>> {
    let bundled = profile.join("bundled");
    if !native || original.is_some() {
        for (p, name) in [("bili", "bilibili-0.1.18"), ("ytm", "ytmusic-1.0.5")] {
            twilight_core::twilight_plugins::runtime::official_bili_fixture::install_pinned(
                name,
                &bundled.join(p),
            )?;
        }
    }
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(profile, None);
    if let Some(src) = original {
        cfg.paths.legacy_userdata_dir = Some(src.into());
        cfg.legacy_sync_on_boot = true;
    }
    cfg.offline_bilibili_fixture = true;
    cfg.bundled_plugins_dir = Some(bundled);
    let mut late = None;
    if native {
        let e = Arc::new(twilight_core::tae::Engine::new()?);
        let output = twilight_core::tae::OutputConfig {
            output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        };
        e.set_output_backend(&output.output)?;
        e.set_output_device(&output.device_id)?;
        e.set_output_config(&output)?;
        if late_attach {
            late = Some(e);
        } else {
            cfg.native_engine = Some(e);
        }
    }
    let rt = TwilightRuntime::new(cfg)?;
    io.block_on(async {
        rt.plugin_manager().discover_plugins().await?;
        rt.plugin_manager().ensure_plugin_active(B).await?;
        rt.plugin_manager().ensure_plugin_active(Y).await?;
        Ok::<_, anyhow::Error>(())
    })?;
    if let Some(e) = late {
        rt.app().attach_native_engine(e)?;
    }
    Ok(rt)
}
pub(super) fn run(out: PathBuf) -> anyhow::Result<()> {
    use std::os::windows::process::CommandExt;
    if std::env::args().nth(3).as_deref() != Some("--child") {
        fs::create_dir(&out)?;
        let out = out.canonicalize()?;
        let root = tempfile::tempdir_in(&out)?;
        let original = root.path().join("source");
        let migrated = root.path().join("upgraded-copy");
        fs::create_dir(&original)?;
        let exe = std::env::current_exe()?;
        for (stage, profile) in [
            ("seed", &original),
            ("retry", &migrated),
            ("again", &migrated),
        ] {
            if stage == "retry" {
                copy_profile(&original, &migrated)?;
            }
            let status = Command::new(&exe)
                .args([
                    out.as_os_str(),
                    "legacy-source-queue".as_ref(),
                    "--child".as_ref(),
                    profile.as_os_str(),
                    stage.as_ref(),
                ])
                .creation_flags(0x08000000)
                .status()?;
            anyhow::ensure!(status.success(), "old queue stage {stage}: {status}");
        }
        return Ok(());
    }
    let profile = PathBuf::from(std::env::args_os().nth(4).unwrap());
    let stage = std::env::args().nth(5).unwrap();
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = open(&profile, stage != "seed", stage == "again", None, &io)?;
    if stage == "seed" {
        return io.block_on(async {
            seed(&rt, &out).await?;
            rt.shutdown_async().await?;
            Ok(())
        });
    }
    let saved: Value = serde_json::from_slice(&fs::read(out.join(if stage == "again" {
        "after-retry-queue.json"
    } else {
        "old-queue.json"
    }))?)?;
    let done = Arc::new(Mutex::new(None));
    let completed = done.clone();
    gpui_platform::application().run(move |c| {
        gpui_tokio::init(c);
        c.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(c).unwrap();
        c.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default())
            .publish_initialized_registry(c);
        c.spawn(async move |cx| {
            let result = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.show = false;
                    o.focus = false;
                    cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
                })?;
                frame(h, cx).await?;
                exercise(h, cx, &rt, &out, &stage, &saved).await
            }
            .await;
            let rr = rt.clone();
            let _ = gpui_tokio::Tokio::spawn(cx, async move { rr.shutdown_async().await }).await;
            *completed.lock().unwrap() = Some(result);
            cx.update(|c| c.quit());
        })
        .detach();
    });
    done.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("missing completion"))?
}
async fn signal(
    rt: &TwilightRuntime,
    id: &str,
    expected: f32,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    let pb = rt.app().playback();
    let e = &pb.native().unwrap().engine;
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut samples = vec![];
    loop {
        cx.background_executor()
            .timer(Duration::from_millis(8))
            .await;
        if pb
            .snapshot()
            .window
            .and_then(|w| w.current)
            .is_some_and(|v| v.track_id == id)
        {
            for _ in 0..8 {
                let Some(p) = e.pull_bridge_pcm_timeline(2048, 2, 16384)? else {
                    break;
                };
                if p.pcm_samples.iter().any(|s| s.abs() > 0.002) {
                    samples.extend(
                        p.pcm_samples
                            .iter()
                            .step_by(p.pcm_info.channels.max(1) as usize)
                            .copied(),
                    );
                }
                if samples.len() >= 4096 {
                    let hz = samples
                        .windows(2)
                        .filter(|v| v[0] <= 0. && v[1] > 0.)
                        .count() as f32
                        * p.pcm_info.sample_rate as f32
                        / samples.len() as f32;
                    if (hz - expected).abs() < 20. {
                        return Ok(
                            json!({"id":id,"hz":hz,"expected":expected,"frames":samples.len(),"sampleRate":p.pcm_info.sample_rate,"channels":p.pcm_info.channels,"peak":samples.iter().copied().map(f32::abs).fold(0_f32,f32::max),"backend":e.playback_info()?.output_info.actual_backend}),
                        );
                    }
                    samples.clear();
                }
            }
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "missing matching Bridge signal for {id}: {:?}",
            pb.snapshot().clock
        );
    }
}
async fn exercise(
    h: H,
    cx: &mut AsyncApp,
    rt: &TwilightRuntime,
    out: &Path,
    stage: &str,
    saved: &Value,
) -> anyhow::Result<()> {
    let pb = rt.app().playback();
    let native = pb.native().unwrap();
    let engine = native.engine.playback_info()?;
    let cold = capture_rows(rt)?;
    let clk = pb.snapshot().clock;
    let position = if stage == "retry" { 0.25 } else { 0.375 };
    anyhow::ensure!(
        cold == *saved
            && clk.track_id == BI
            && clk.state == State::Paused
            && (clk.position - position).abs() < 0.015,
        "wrong restored cursor or position: {cold}, {clk:?}"
    );
    anyhow::ensure!(
        engine.output_info.actual_backend == "bridge-pcm"
            && engine.state != twilight_core::tae::types::PlaybackState::Playing
            && engine.duration <= 0.001,
        "decoder started on cold restore"
    );
    anyhow::ensure!(
        rt.app().settings().snapshot().streaming_active_provider == "ytm",
        "cold restore changed chosen streaming source"
    );
    if stage == "again" {
        fs::write(
            out.join("second-restart-receipt.json"),
            serde_json::to_vec_pretty(
                &json!({"queue":cold,"position":clk.position,"state":clk.state,"output":engine.output_info.actual_backend}),
            )?,
        )?;
        snap(h, cx, out, "second-restart")?;
        return Ok(());
    }
    click(h, "pb-queue", cx)?;
    frame(h, cx).await?;
    snap(h, cx, out, "old-session-paused")?;
    click(h, "pb-queue", cx)?;
    frame(h, cx).await?;
    pb.set_volume(0.8)?;
    click(h, "pb-play-pause", cx)?;
    let until = Instant::now() + Duration::from_secs(12);
    let denied = loop {
        frame(h, cx).await?;
        if let Some(s) = h.update(cx, |v, _, _| v.runtime_error.clone())? {
            break s;
        }
        anyhow::ensure!(
            Instant::now() < until,
            "expired account did not produce a denial"
        );
    };
    let after = pb.snapshot().clock;
    anyhow::ensure!(
        capture_rows(rt)? == cold
            && after.state == State::Paused
            && (after.position - position).abs() < 0.015,
        "denial mutated restored queue or clock"
    );
    snap(h, cx, out, "account-denied")?;
    auth(rt)?;
    click(h, "pb-play-pause", cx)?;
    let bili = signal(rt, BI, 330., cx).await?;
    anyhow::ensure!(capture_rows(rt)? == cold);
    snap(h, cx, out, "recovered-duplicate")?;
    click(h, "pb-next", cx)?;
    let yt = signal(rt, YI, 660., cx).await?;
    snap(h, cx, out, "next-source")?;
    click(h, "pb-prev", cx)?;
    signal(rt, BI, 330., cx).await?;
    click(h, "pb-prev", cx)?;
    let local = signal(rt, LOCAL, 220., cx).await?;
    click(h, "pb-next", cx)?;
    signal(rt, BI, 330., cx).await?;
    pb.pause()?;
    pb.seek(0.375)?;
    pb.save_playback_session(PlaybackResumeMode::TrackAndPosition)?;
    let finalq = capture_rows(rt)?;
    anyhow::ensure!(
        finalq["rows"] == cold["rows"]
            && finalq["current"] == cold["current"]
            && finalq["queue"] == cold["queue"]
            && finalq["index"] == cold["index"]
    );
    fs::write(
        out.join("after-retry-queue.json"),
        serde_json::to_vec_pretty(&finalq)?,
    )?;
    fs::write(
        out.join("recovery-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"seedCursor":cold,"firstBoot":position,"denied":denied,"didNotReplaceQueueWhenDenied":true,"resumed":bili,"otherProvider":yt,"local":local,"savedPosition":0.375,"finalQueue":finalq}),
        )?,
    )?;
    Ok(())
}
#[path = "electron_active_resume_probe.rs"]
mod originals;
pub(super) use originals::run_electron;
