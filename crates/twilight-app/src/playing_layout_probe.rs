//! Switching between the classic and the Apple Music style playing page, through the real
//! controller, settings store and shell. The window stays hidden and the audio is a silent file.
use super::lyrics_settings_probe::{anchor, click, frame, hidden, key};
use super::*;
use gpui::AsyncApp;
use std::path::Path;
use twilight_core::NowPlayingLayout::{self, AppleMusic, Classic};
use twilight_core::tae::{Engine, OutputBackend, OutputConfig};
use twilight_core::twilight_media::lyrics::{LyricSourcePreference, LyricTrackOverride};

type H = WindowHandle<TwilightDesktopApp>;

/// The saved choice, the page on screen and the chrome around it have to agree.
fn expect(h: H, rt: &TwilightRuntime, name: &str, saved: NowPlayingLayout, apple: bool, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, window, cx| {
        hidden(window)?;
        let layout = rt.app().settings().snapshot().now_playing_layout;
        let shown = app.playing_music.read(cx).shows_apple_page();
        let chrome = !app.shell.read(cx).model.window.hides_chrome();
        anyhow::ensure!(
            (layout, shown, chrome) == (saved, apple, !apple),
            "{name}: saved {layout:?}, Apple page {shown}, chrome {chrome}"
        );
        window.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok(())
    })?
}

fn press(h: H, x: f32, y: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        let (position, button) = (gpui::point(px(x), px(y)), gpui::MouseButton::Left);
        for event in [
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position, ..Default::default() }),
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent { button, position, click_count: 1, ..Default::default() }),
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent { button, position, click_count: 1, ..Default::default() }),
        ] {
            window.dispatch_event(event, cx);
        }
        Ok(())
    })?
}

pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::tempdir_in(&out)?;
    // Set before any runtime thread starts: every write stays inside this fixture.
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
        crate::fonts::register_bundled_fonts(cx).expect("packaged fonts");
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.spawn(async move |cx| {
            let run = exercise(profile, out, cx).await;
            *finished.lock().unwrap() = Some(run);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result.lock().unwrap().take().ok_or_else(|| anyhow::anyhow!("probe did not finish"))?
}

fn silent_wav(path: &Path, seconds: u32) -> anyhow::Result<()> {
    let bytes = 48000 * 4 * seconds;
    let mut audio = Vec::with_capacity(44 + bytes as usize);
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
    Ok(fs::write(path, audio)?)
}

/// The compact bar's spectrum has to leave the cover, the song details and the queue readable.
async fn spectrum(h: H, rt: &TwilightRuntime, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let saved = rt.app().settings().snapshot().player_bar;
    let bar = |spectrum: bool| serde_json::json!({"mode":"compact","modeSource":"user","visibility":"visible","playingPageMode":"inherit",
        "playingPageVisibility":"inherit","compactVisualizerEnabled":spectrum});
    let show = |value: Option<serde_json::Value>, cx: &mut AsyncApp| -> anyhow::Result<()> {
        rt.app().update_settings(|s| s.player_bar = value)?;
        h.update(cx, |app, _, cx| app.sync_shell_chrome(cx))?;
        Ok(())
    };
    let shot = |name: &str, cx: &mut AsyncApp| {
        // A hidden window does not poll the analyzer, so paint a fixed spectrum.
        h.update(cx, |app, _, cx| {
            app.shell.update(cx, |shell, _| {
                shell.model.playback.is_playing = true;
                shell.model.playback.spectrum = (0..256).map(|i| 0.9 - i as f32 / 400.).collect();
            });
        })?;
        cx.update_window(h.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.render_to_image()?.save(out.join(format!("{name}.png")))?;
            let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let bounds: std::collections::BTreeMap<_, _> = audit.elements.iter()
                .filter(|(id, _)| id.starts_with("playing-") || id.starts_with("pb-") || id.starts_with("queue-")).collect();
            fs::write(out.join(format!("{name}.json")), serde_json::to_vec_pretty(&bounds)?)?;
            Ok::<_, anyhow::Error>(())
        })?
    };
    for enabled in [true, false] {
        let name = if enabled { "spectrum" } else { "no-spectrum" };
        show(Some(bar(enabled)), cx)?;
        frame(h, cx).await?;
        let model = h.update(cx, |app, _, cx| {
            let model = &app.shell.read(cx).model;
            (model.player_bar_mode, model.compact_visualizer_enabled)
        })?;
        anyhow::ensure!(model == (twilight_shell::player_bar::PlayerBarMode::Compact, enabled), "{name}: {model:?}");
        shot(name, cx)?;
        click(h, "pb-queue", cx)?;
        frame(h, cx).await?;
        shot(&format!("{name}-queue"), cx)?;
        click(h, "pb-queue", cx)?;
        frame(h, cx).await?;
    }
    // A bar material belongs behind the controls, never behind the spectrum above them.
    show(Some(bar(true)), cx)?;
    frame(h, cx).await?;
    use twilight_theme::{ComponentMaterialColorSource, ComponentMaterialMode, ComponentMaterialSettings};
    let custom = ComponentMaterialColorSource::Custom;
    for (mode, color_source) in [
        (ComponentMaterialMode::Solid, custom),
        (ComponentMaterialMode::Frosted, custom),
        (ComponentMaterialMode::Solid, ComponentMaterialColorSource::Auto),
    ] {
        let material = ComponentMaterialSettings {
            mode,
            color_source,
            color: "#ff00ff".into(),
            opacity: 100.,
            ..Default::default()
        };
        let name = format!("spectrum-{mode:?}-{color_source:?}").to_lowercase();
        h.update(cx, |app, _, cx| {
            app.shell.update(cx, |shell, _| {
                shell.model.player_bar_materials = Some([material.clone(), material]);
            });
        })?;
        shot(&name, cx)?;
        let image = image::open(out.join(format!("{name}.png")))?.to_rgba8();
        let scale = image.height() as f32
            / cx.update_window(h.into(), |_, window, _| window.viewport_size().height.as_f32())?;
        let filled = |from_bottom: f32| {
            let [r, g, b, _] = image.get_pixel(3, image.height() - (from_bottom * scale) as u32).0;
            if color_source == custom { r > 200 && g < 60 && b > 200 } else { [r, g, b] == [0x24; 3] }
        };
        anyhow::ensure!(filled(12.), "{name}: the controls lost their material");
        anyhow::ensure!(!filled(78. + 50.) && !filled(78. + 8.), "{name}: the spectrum has a solid block behind it");
    }
    show(saved, cx)?;
    frame(h, cx).await
}

async fn exercise(profile: tempfile::TempDir, out: PathBuf, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(profile.path(), None))?;
    let bridge = OutputConfig {
        output: OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    rt.app().update_settings(|s| {
        s.watch_library = false;
        s.smtc_enabled = false;
        s.onboarding_completed = true;
        s.online_lyrics_fallback = false;
        s.audio_output = bridge.output.clone();
        s.audio_device = bridge.device_id.clone();
        s.audio_processing.direct_mode = false;
        s.software_volume = 0.7;
    })?;
    let engine = Arc::new(Engine::new()?);
    rt.app().attach_native_engine(engine.clone())?;
    engine.set_output_backend(&bridge.output)?;
    engine.set_output_device(&bridge.device_id)?;
    engine.set_output_config(&bridge)?;
    rt.app().playback().apply_output_config(bridge)?;

    let wav = profile.path().join("silent.wav");
    silent_wav(&wav, 40)?;
    rt.app().lyrics().set_track_override("layout-probe", LyricTrackOverride {
        source: LyricSourcePreference::Manual,
        original: Some("[00:01.00]Paper lanterns on the water\n[00:04.00]We were never in a hurry\n[00:08.00]Hold the note until it fades".into()),
        translation: Some("[00:01.00]水面上的纸灯笼\n[00:04.00]我们从不着急\n[00:08.00]把这个音留到它消散".into()),
        ..Default::default()
    })?;
    rt.app().lyrics().set_display_layers(true, true, false)?;
    let item = QueueInsertItem {
        track_id: "layout-probe".into(),
        snapshot_json: Some(serde_json::json!({"title":"Paper Lanterns","artist":"Echo Quartet","album":"Night Garden","filePath":wav,"source":"local","duration":40}).to_string()),
    };
    rt.app().playback().load_tracks(&[item], 0, PlaybackOrderMode::Sequential, "layout-probe", false)?;

    let h = cx.update(|cx| {
        SessionContext::new(Some(rt.clone()), None, Default::default()).publish(cx);
        let mut options = main_window_options(cx);
        options.show = false;
        options.focus = false;
        options.window_bounds = Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.), px(0.)), size(px(1280.), px(800.)))));
        cx.open_window_sync(options, |w, cx| {
            cx.new(|cx| {
                let mut app = TwilightDesktopApp::new(None, w, cx);
                app.runtime = Some(rt.clone());
                app.dialogs_host.update(cx, |d, _| d.model.active_dialog = None);
                app.project_playback(&rt, &rt.app().playback().snapshot(), cx);
                app.set_playing_page_open(true, cx);
                app
            })
        })
    })?;
    for _ in 0..40 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| app.playing_music.read(cx).model.lines.len())? == 3 {
            break;
        }
    }
    expect(h, &rt, "1-classic", Classic, false, &out, cx)?;
    spectrum(h, &rt, &out, cx).await?;

    // The third round button of the classic page.
    press(h, 162., 76., cx)?;
    frame(h, cx).await?;
    frame(h, cx).await?;
    expect(h, &rt, "2-apple", AppleMusic, true, &out, cx)?;

    // Volume and translation act on the player, not only on the page.
    click(h, "apple-volume", cx)?;
    frame(h, cx).await?;
    click(h, "apple-mute", cx)?;
    frame(h, cx).await?;
    frame(h, cx).await?;
    frame(h, cx).await?;
    let volume = rt.app().playback().snapshot().volume;
    anyhow::ensure!(volume == 0., "mute left the volume at {volume}");
    expect(h, &rt, "3-muted", AppleMusic, true, &out, cx)?;
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    click(h, "apple-translate", cx)?;
    frame(h, cx).await?;
    click(h, "apple-show-translation", cx)?;
    frame(h, cx).await?;
    let model = h.update(cx, |app, _, cx| app.playing_music.read(cx).model.show_translation)?;
    anyhow::ensure!(!model && !rt.app().lyrics().display_preferences().0, "translation stayed on");

    // Escape closes the menu first and only then the page.
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    expect(h, &rt, "4-menu-closed", AppleMusic, true, &out, cx)?;

    // Styling lyrics needs the classic page, and leaves the choice alone.
    let customizer = |cx: &mut AsyncApp| h.update(cx, |app, _, cx| app.handle_playing_action(PlayingMusicAction::ToggleCustomizer, cx));
    customizer(cx)?;
    frame(h, cx).await?;
    expect(h, &rt, "5-lyric-editor", AppleMusic, false, &out, cx)?;
    customizer(cx)?;
    frame(h, cx).await?;
    expect(h, &rt, "6-back-from-editor", AppleMusic, true, &out, cx)?;

    click(h, "apple-more", cx)?;
    frame(h, cx).await?;
    click(h, "apple-classic", cx)?;
    frame(h, cx).await?;
    frame(h, cx).await?;
    expect(h, &rt, "7-classic-again", Classic, false, &out, cx)?;

    // The same choice in Settings.
    h.update(cx, |app, _, cx| {
        app.set_playing_page_open(false, cx);
        app.refresh_settings_projection();
        app.set_active_tool(Some(TitleBarTool::Settings), cx);
        app.shared.lock().unwrap().settings_workspace.active_section = SettingsSectionKey::Lyrics;
        cx.notify();
    })?;
    frame(h, cx).await?;
    anchor(h, "lyrics-page-style", cx).await?;
    click(h, "lyrics-page-apple", cx)?;
    frame(h, cx).await?;
    h.update(cx, |app, window, _| {
        let chosen = app.shared.lock().unwrap().settings_workspace.apple_lyrics_page;
        anyhow::ensure!(chosen, "Settings do not show the new choice");
        window.render_to_image()?.save(out.join("8-settings.png"))?;
        Ok::<_, anyhow::Error>(())
    })??;
    h.update(cx, |app, _, cx| {
        app.set_active_tool(None, cx);
        app.set_playing_page_open(true, cx);
    })?;
    frame(h, cx).await?;
    expect(h, &rt, "9-opened-from-settings", AppleMusic, true, &out, cx)?;
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    let open = h.update(cx, |app, _, cx| {
        let window = &app.shell.read(cx).model.window;
        (window.immersive, window.hides_chrome())
    })?;
    anyhow::ensure!(open == (false, false), "leaving the page: {open:?}");

    rt.app().prepare_shutdown()?;
    let reopened = twilight_core::AppCore::bootstrap(AppCorePaths::isolated(profile.path()), None, false)?;
    anyhow::ensure!(reopened.settings().snapshot().now_playing_layout == AppleMusic, "the choice was not saved");
    h.update(cx, |_, window, _| window.remove_window())?;
    println!("playing layout probe passed");
    Ok(())
}
