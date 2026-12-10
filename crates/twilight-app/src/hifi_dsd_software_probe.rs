//! Hidden native library selection → engine → pull-only PCM capture. Requires purpose-made local fixtures.
use super::{
    lyrics_settings_probe::{click, frame, hidden},
    *,
};
use anyhow::{Context as _, ensure};
use gpui::AsyncApp;
use serde_json::{Value, json};
use std::path::Path;
type H = WindowHandle<TwilightDesktopApp>;

fn capture(rt: &TwilightRuntime, n: usize, out: &Path, name: &str) -> anyhow::Result<Value> {
    let e = &rt.app().playback().native().unwrap().engine;
    let mut data = Vec::with_capacity(n * 4096);
    let limit = Instant::now() + Duration::from_secs(4);
    while data.len() < n * 512 * 2 * 4 {
        ensure!(Instant::now() < limit, "no active PCM: {name}");
        std::thread::sleep(Duration::from_millis(12));
        let p = e
            .pull_bridge_pcm_timeline(512, 2, 16384)?
            .context("no Bridge frame")?;
        ensure!(p.pcm_info.sample_rate == 48000 && p.pcm_info.channels == 2);
        if !p.pcm_samples.iter().any(|x| x.abs() > 0.00001) {
            continue;
        }
        for x in p.pcm_samples {
            data.extend(x.to_le_bytes())
        }
    }
    fs::write(out.join(format!("{name}.f32le")), data)?;
    let raw: Value = serde_json::from_str(&e.playback_info_json()?)?;
    ensure!(raw["outputInfo"]["actualBackend"] == "bridge-pcm");
    Ok(raw)
}
fn shot(h: H, cx: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })?
}
async fn run_ui(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    frame(h, cx).await?;
    let rows = h.update(cx, |v, _, _| {
        v.library_view
            .as_ref()
            .context("no library view")?
            .lock()
            .unwrap()
            .rows(0..16)
            .map_err(anyhow::Error::from)
    })??;
    let titles = rows
        .iter()
        .map(|(_, r)| r.title.as_str())
        .collect::<Vec<_>>();
    ensure!(
        titles.len() == 5,
        "expected original 5 rows, got {titles:?}"
    );
    let pb = rt.app().playback();
    pb.set_volume(1.)?;
    let mut result = serde_json::Map::new();
    for title in ["Surround One", "Song One", "Song Two", "Lake", "Reeds"] {
        let (index, row) = rows
            .iter()
            .find(|(_, r)| r.title == title)
            .with_context(|| format!("{title}: {titles:?}"))?;
        super::catalog_table_probe::pointer(h, *index, cx)?;
        let limit = Instant::now() + Duration::from_secs(8);
        loop {
            let p = pb.native().unwrap().engine.playback_info()?;
            if pb.snapshot().clock.track_id == row.id
                && p.source.len() > 0
                && p.state == twilight_core::tae::PlaybackState::Playing
            {
                break;
            }
            ensure!(
                Instant::now() < limit,
                "{title}: {:?} {}. queue {:?}",
                p.state,
                p.source,
                pb.snapshot().clock
            );
            cx.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        let clip = matches!(title, "Lake" | "Reeds");
        let initial = capture(
            rt,
            if clip { 16 } else { 1 },
            out,
            &format!("{title}.start"),
        )?;
        let mut states = json!({"selectedId":row.id,"initial":initial});
        if clip {
            pb.seek(6.)?;
            states["seek"] = capture(rt, 16, out, &format!("{title}.seek"))?;
            pb.pause()?;
            let e = &pb.native().unwrap().engine;
            states["paused"] = serde_json::from_str(&e.playback_info_json()?)?;
            let hold = states["paused"]["position"]
                .as_f64()
                .context("missing position")?;
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            ensure!(
                (e.playback_info()?.position - hold).abs() < 0.03,
                "paused position moved"
            );
            pb.play()?;
            states["resumed"] = capture(rt, 16, out, &format!("{title}.resume"))?;
        }
        result.insert(title.into(), states);
        fs::write(out.join("native.json"), serde_json::to_vec_pretty(&result)?)?;
    }
    frame(h, cx).await?;
    shot(h, cx, out, "native-library")?;
    h.update(cx, |v, _, cx| v.navigate_to_page("local-home", cx))?;
    frame(h, cx).await?;
    // Same keyboard activation as the Vue reference. Do not invent pointer coordinates for an off-screen card.
    h.update(cx, |v, w, cx| {
        v.home_signal
            .panel
            .as_ref()
            .context("no local signal card")
            .map(|p| p.read(cx).trigger.clone())
            .map(|focus| focus.focus(w, cx))
    })??;
    super::lyrics_settings_probe::key(h, "enter", cx)?;
    frame(h, cx).await?;
    click(h, "home-signal-refresh", cx)?;
    let limit = Instant::now() + Duration::from_secs(10);
    let (wire, model) = loop {
        frame(h, cx).await?;
        let (wire, model, open) = h.update(cx, |v, _, cx| {
            let p = v.home_signal.panel.as_ref().unwrap().read(cx);
            (
                v.home_signal.wire.clone(),
                serde_json::to_value(&p.data).unwrap(),
                p.open,
            )
        })?;
        if let Some(w) = wire
            && open
            && w["playback"]["source"]
                .as_str()
                .is_some_and(|s| s.ends_with("Reeds.dff"))
        {
            break (w, model);
        }
        ensure!(Instant::now() < limit, "no live DFF in signal dialog");
    };
    shot(h, cx, out, "native-dialog")?;
    fs::write(
        out.join("bridge-wire.json"),
        serde_json::to_vec_pretty(&wire)?,
    )?;
    fs::write(out.join("signal.json"), serde_json::to_vec_pretty(&model)?)?;
    pb.pause()?;
    pb.seek(7.25)?;
    let clock = pb.snapshot().clock;
    fs::write(
        out.join("exit-state.json"),
        serde_json::to_vec_pretty(&json!({"track":clock.track_id,"position":clock.position}))?,
    )?;
    Ok(())
}
pub fn run(media: PathBuf, out: PathBuf, reopen: bool) -> anyhow::Result<()> {
    ensure!(
        media.join("Reeds.dff").is_file()
            && media.join("Lake.dsf").is_file()
            && media.join("Twilight Album.iso").is_file()
    );
    if !reopen {
        fs::create_dir(&out)?;
    }
    let profile = out.join("profile");
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(profile.join("none"));
    let ex = tokio::runtime::Runtime::new()?;
    let rt = ex.block_on(async { TwilightRuntime::new(cfg) })?;
    let output = twilight_core::tae::OutputConfig {
        output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    if !reopen {
        ex.block_on(rt.choose_metadata_setup(false))?;
        rt.app().update_settings(|s| {
            s.theme = ThemeMode::Light;
            s.onboarding_completed = true;
            s.home_page_mode = twilight_core::settings::HomePageMode::Local;
            s.playback_resume_mode = twilight_core::settings::PlaybackResumeMode::TrackAndPosition;
            s.watch_library = false;
            s.smtc_enabled = false;
            s.audio_output = output.output.clone();
            s.audio_device = output.device_id.clone();
            s.audio_output_config = output.clone();
        })?;
    } else {
        ensure!(
            rt.app()
                .settings()
                .snapshot()
                .audio_processing
                .dsd_output_mode
                == twilight_core::tae::DsdMode::Pcm,
            "DSD PCM option was not restored"
        );
    }
    rt.app()
        .attach_native_engine(Arc::new(twilight_core::tae::Engine::new()?))?;
    let pb = rt.app().playback();
    let n = pb.native().unwrap();
    n.engine.set_output_backend(&output.output)?;
    n.engine.set_output_device(&output.device_id)?;
    n.engine.set_output_config(&output)?;
    pb.apply_output_config(output)?;
    if !reopen {
        crate::playback_settings::apply(
            rt.app(),
            &twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand::Select(
                "dsdOutputMode".into(),
                "pcm".into(),
            ),
        )?;
    }
    if !reopen {
        rt.app()
            .scan_directory(vec![media], twilight_core::ScanMode::Full)?;
    }
    let end = rt.clone();
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        SessionContext::new(Some(rt.clone()), None, Default::default())
            .publish_initialized_registry(cx);
        cx.spawn(async move |cx| {
            let val = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.show = false;
                    o.focus = false;
                    o.window_bounds = Some(WindowBounds::Windowed(Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        size(px(1264.), px(727.)),
                    )));
                    cx.open_window_sync(o, |w, cx| {
                        cx.new(|cx| {
                            let mut v = TwilightDesktopApp::new(None, w, cx);
                            ActiveThemeState::update_global(cx,|t|t.set_mode(ThemeMode::Light,false));v.navigate_to_page("allSongs", cx);
                            v
                        })
                    })
                })?;
                if reopen {
                    frame(h,cx).await?;
                    let pb=rt.app().playback(); let saved:Value=serde_json::from_slice(&fs::read(out.join("exit-state.json"))?)?;
                    let clock=pb.snapshot().clock;
                    ensure!(clock.state==twilight_core::PlaybackTransportState::Paused && saved["track"]==clock.track_id && (clock.position-7.25).abs()<0.02, "cold restore: {clock:?}");
                    click(h,"pb-play-pause",cx)?;frame(h,cx).await?;
                    let info=capture(&rt,16,&out,"Reeds.cold")?;
                    ensure!(info["source"].as_str().is_some_and(|s|s.ends_with("Reeds.dff")) && info["position"].as_f64().is_some_and(|s|(7.2..8.1).contains(&s)), "cold playback: {info}");
                    pb.pause()?;fs::write(out.join("cold.json"),serde_json::to_vec_pretty(&json!({"track":clock.track_id,"restoredAt":clock.position,"state":"paused","playback":info}))?)?;
                    Ok(())
                }else{run_ui(h, &rt, &out, cx).await}
            }
            .await;
            *done.lock().unwrap() = Some(val);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ex.block_on(end.shutdown_async())?;
    result.lock().unwrap().take().context("missing result")?
}
