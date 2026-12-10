use super::lyrics_settings_probe::{click, frame, hidden, key};
use super::*;
use gpui::AsyncApp;
use serde_json::{Value, json};
use twilight_core::tae::{Engine, OutputBackend, OutputConfig};
type H = WindowHandle<TwilightDesktopApp>;
fn snap(
    h: H,
    name: &str,
    value: f64,
    open: bool,
    out: &std::path::Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    h.update(cx, |v, w, cx| {
        hidden(w)?;
        let rt=v.runtime.as_ref().unwrap();
        let p=rt.app().playback();
        let model=&v.shell.read(cx).model;
        let info=p.native().unwrap().engine.playback_info()?;
        anyhow::ensure!(info.output_info.actual_backend=="bridge-pcm","unexpected output");
        anyhow::ensure!((info.volume-value).abs()<0.0001 && (p.snapshot().volume-value).abs()<0.0001 && (f64::from(model.playback.volume)-value).abs()<0.0001 && model.volume_drawer_open==open,"{name}: panel {}, engine {}, core {}, shell {}", model.volume_drawer_open,info.volume,p.snapshot().volume,model.playback.volume);
        let b=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let json=json!({"open":open,"volume":info.volume,"actualOutput":info.output_info.actual_backend,"speaker":b.get("pb-volume"),"drawer":if open{b.get("volume-drawer")}else{None},"slider":if open{b.get("volume-track")}else{None}});
        if open{
            let r=b["volume-drawer"][0];let a=b["pb-volume"][0];
            anyhow::ensure!((a[0]+a[2]/2.-r[0]-r[2]/2.).abs()<1.5,"{name}: horizontal anchor offset: {json}");
        }
        w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;
        Ok(json)
    })?
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.path());
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let finished = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.spawn(async move |cx| {
            let run = capture(profile, out, cx).await;
            *finished.lock().unwrap() = Some(run);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe did not finish"))?
}

async fn capture(
    profile: tempfile::TempDir,
    out: PathBuf,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
        profile.path(),
        None,
    ))?;
    let bridge = OutputConfig {
        output: OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    rt.app().update_settings(|s| {
        s.watch_library = false;
        s.smtc_enabled = false;
        s.onboarding_completed = true;
        s.audio_output = bridge.output.clone();
        s.audio_device = bridge.device_id.clone();
        s.software_volume = 0.7;
        s.audio_processing.direct_mode = false;
    })?;
    let engine = Arc::new(Engine::new()?);
    rt.app().attach_native_engine(engine.clone())?;
    engine.set_output_backend(&bridge.output)?;
    engine.set_output_device(&bridge.device_id)?;
    engine.set_output_config(&bridge)?;
    let route = rt.app().playback().apply_output_config(bridge)?;
    anyhow::ensure!(
        route.committed_config.output.as_str() == "bridge-pcm"
            && engine.playback_info()?.output_info.actual_backend == "bridge-pcm"
    );
    // Real paused queue; a disposable silent PCM file keeps the source decoder local.
    let wav = profile.path().join("silent.wav");
    let bytes = 48000u32 * 2 * 2;
    let mut audio = Vec::new();
    audio.extend(b"RIFF");
    audio.extend((36 + bytes).to_le_bytes());
    audio.extend(b"WAVEfmt ");
    audio.extend(16u32.to_le_bytes());
    audio.extend(1u16.to_le_bytes());
    audio.extend(2u16.to_le_bytes());
    audio.extend(48000u32.to_le_bytes());
    audio.extend(192000u32.to_le_bytes());
    audio.extend(4u16.to_le_bytes());
    audio.extend(16u16.to_le_bytes());
    audio.extend(b"data");
    audio.extend(bytes.to_le_bytes());
    audio.resize(44 + bytes as usize, 0);
    fs::write(&wav, audio)?;
    let item=QueueInsertItem{track_id:"volume-probe".into(),snapshot_json:Some(json!({"title":"Night Bloom","artist":"Echo Quartet","album":"Night Garden","filePath":wav,"source":"local","duration":1}).to_string())};
    rt.app().playback().load_tracks(
        &[item],
        0,
        PlaybackOrderMode::Sequential,
        "volume-probe",
        false,
    )?;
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
                v.runtime = Some(rt.clone());
                v.dialogs_host
                    .update(cx, |d, _| d.model.active_dialog = None);
                v.project_playback(&rt, &rt.app().playback().snapshot(), cx);
                v
            })
        })
    })?;
    frame(h, cx).await?;
    click(h, "pb-volume", cx)?;
    frame(h, cx).await?;
    let mut states = serde_json::Map::new();
    states.insert("opened".into(), snap(h, "opened", 0.70, true, &out, cx)?);
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>().elements["pb-volume"][0];
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(px(a[0] + a[2] / 2.), px(a[1] + a[3] / 2.)),
                delta: gpui::ScrollDelta::Lines(gpui::point(0., 9.)),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await?;
    states.insert("wheel".into(), snap(h, "wheel", 0.73, true, &out, cx)?);
    click(h, "volume-track", cx)?;
    frame(h, cx).await?;
    for (k, name, want) in [("home", "silent", 0.), ("up", "one", 0.01)] {
        key(h, k, cx)?;
        frame(h, cx).await?;
        states.insert(name.into(), snap(h, name, want, true, &out, cx)?);
    }
    let playback = rt.app().playback();
    anyhow::ensure!(
        playback.toggle_user_mute()? == 0. && (playback.toggle_user_mute()? - 0.01).abs() < 0.00001
    );
    click(h, "volume-unity-btn", cx)?;
    frame(h, cx).await?;
    states.insert("unity".into(), snap(h, "unity", 1., true, &out, cx)?);
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    states.insert("closed".into(), snap(h, "closed", 1., false, &out, cx)?);
    rt.app()
        .update_settings(|s| s.audio_device_profiles.volume_ceiling = 0.48)?;
    click(h, "pb-volume", cx)?;
    frame(h, cx).await?;
    click(h, "volume-unity-btn", cx)?;
    frame(h, cx).await?;
    states.insert("ceiling".into(), snap(h, "ceiling", 0.48, true, &out, cx)?);
    // The popup follows the actual button, not an assumed offset from the right edge.
    h.update(cx, |v, _, cx| {
        v.shell.update(cx, |shell, cx| {
            let r = &mut shell.model.player_bar_layout.standard;
            let speaker = twilight_shell::player_bar::PlayerBarControlId::Volume;
            r.right.retain(|id| *id != speaker);
            r.left.insert(0, speaker);
            cx.notify();
        })
    })?;
    frame(h, cx).await?;
    let moved = snap(h, "reordered", 0.48, true, &out, cx)?;
    anyhow::ensure!(
        moved["speaker"][0][0].as_f64().unwrap() < 260.,
        "speaker was not reordered"
    );
    states.insert("reordered".into(), moved);
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let position = gpui::point(px(450.), px(360.));
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await?;
    states.insert(
        "dismissed".into(),
        snap(h, "dismissed", 0.48, false, &out, cx)?,
    );
    rt.app().prepare_shutdown()?;
    let reopened =
        twilight_core::AppCore::bootstrap(AppCorePaths::isolated(profile.path()), None, false)?;
    anyhow::ensure!((reopened.playback().snapshot().volume - 0.48).abs() < 0.00001);
    fs::write(
        out.join("gpui.json"),
        serde_json::to_vec_pretty(
            &json!({"states":states,"reopened":reopened.playback().snapshot().volume}),
        )?,
    )?;
    h.update(cx, |_, w, _| w.remove_window())?;
    Ok::<_, anyhow::Error>(())
}
