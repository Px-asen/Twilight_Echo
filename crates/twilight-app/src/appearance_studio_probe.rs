//! Hidden native whole-studio acceptance with a real profile and process-local input.
use super::lyrics_settings_probe::{click, frame, hidden};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use serde_json::json;
use std::path::Path;
type H = WindowHandle<TwilightDesktopApp>;

/// Match the rendered GPUI viewport, not Win32's outer/client size convention.
/// The window stays hidden and receives no OS-level focus or input.
fn resize_viewport(h: H, hwnd: usize, desired: [i32; 2], cx: &mut AsyncApp)
    -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + '_>>
{
    Box::pin(async move {
        let mut requested = desired;
        let mut actual = [0, 0];
        for _ in 0..3 {
            let size = requested;
            cx.background_executor().spawn(async move {
                super::settings_navigation_probe::size_hidden(hwnd, size[0], size[1])
            }).await?;
            for _ in 0..5 { frame(h, cx).await?; }
            actual = h.update(cx, |_, w, _| [
                w.viewport_size().width.as_f32().round() as i32,
                w.viewport_size().height.as_f32().round() as i32,
            ])?;
            if actual == desired { return Ok(()); }
            requested = [requested[0] + desired[0] - actual[0], requested[1] + desired[1] - actual[1]];
        }
        anyhow::bail!("native viewport {actual:?} did not match the source input {desired:?}")
    })
}

#[path="appearance_studio_trial_probe.rs"] mod trial;
#[path="appearance_camera_probe.rs"] mod camera;
#[path="appearance_css_probe.rs"] mod css_probe;
#[path="shell_css_probe.rs"] mod shell_css_probe;
#[path="background_css_probe.rs"] mod background_css_probe;
#[path="card_background_css_probe.rs"] mod card_background_css_probe;
#[path="home_copy_probe.rs"] mod home_copy_probe;
#[path="home_shortcuts_probe.rs"] mod home_shortcuts_probe;
#[path="home_recent_probe.rs"] mod home_recent_probe;
#[path="home_lower_probe.rs"] mod home_lower_probe;
#[path="home_density_probe.rs"] mod home_density_probe;
#[path="standard_seek_probe.rs"] mod standard_seek_probe;
#[path="network_form_probe.rs"] mod network_form_probe;
#[path="about_motion_probe.rs"] mod about_motion_probe;
#[path="app_update_probe.rs"] mod app_update_probe;
#[path="standard_player_probe.rs"] mod standard_player_probe;
#[path="playing_chrome_probe.rs"] mod playing_chrome_probe;
#[path="playing_background_probe.rs"] mod playing_background_probe;
#[path="media_css_probe.rs"] mod media_css_probe;
#[path="container_css_probe.rs"] mod container_css_probe;
#[path="library_css_probe.rs"] mod library_css_probe;
#[path="home_css_probe.rs"] mod home_css_probe;
#[path="home_shelves_css_probe.rs"] mod home_shelves_css_probe;
#[path="archive_css_probe.rs"] mod archive_css_probe;
#[path="home_transport_css_probe.rs"] mod home_transport_css_probe;
#[path="album_css_probe.rs"] mod album_css_probe;
#[path="playing_css_probe.rs"] mod playing_css_probe;
#[path="playing_lyrics_css_probe.rs"] mod playing_lyrics_css_probe;
#[path="titlebar_css_probe.rs"] mod titlebar_css_probe;
#[path="streaming_css_probe.rs"] mod streaming_css_probe;
#[path="collection_css_probe.rs"] mod collection_css_probe;
#[path="artist_css_probe.rs"] mod artist_css_probe;
#[path="genre_css_probe.rs"] mod genre_css_probe;
#[path="playlist_css_probe.rs"] mod playlist_css_probe;

/// A local fixture that the real audio host can open without sending sound to
/// the user's device. The unwritten PCM region contains only zeroes.
fn write_silent_wave(path: &Path, rate: u32, bits: u16, duration: f64) -> anyhow::Result<()> {
    use std::io::Write as _;

    let channels = 2u16;
    let frame = channels * (bits / 8);
    let byte_rate = rate * u32::from(frame);
    let frames = (duration * f64::from(rate)).round() as u32;
    let bytes = frames * u32::from(frame);
    let mut header = Vec::from(&b"RIFF"[..]);
    header.extend((bytes + 36).to_le_bytes());
    header.extend(b"WAVEfmt ");
    header.extend(16u32.to_le_bytes());
    header.extend(1u16.to_le_bytes());
    header.extend(channels.to_le_bytes());
    header.extend(rate.to_le_bytes());
    header.extend(byte_rate.to_le_bytes());
    header.extend(frame.to_le_bytes());
    header.extend(bits.to_le_bytes());
    header.extend(b"data");
    header.extend(bytes.to_le_bytes());
    let mut file = fs::File::create(path)?;
    file.write_all(&header)?;
    file.set_len(u64::from(bytes) + header.len() as u64)?;
    Ok(())
}

async fn settle(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    frame(h, cx).await?;
    frame(h, cx).await?;
    let evidence = cx.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get("appearance-native-state")
            .cloned()
    });
    if !evidence.as_ref().is_some_and(|v| v[0][0] > 0.) {
        let viewport = cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get("appearance-native-viewport")
                .cloned()
        });
        eprintln!("appearance probe: preview viewport before failure = {viewport:?}");
    }
    anyhow::ensure!(
        evidence.as_ref().is_some_and(|v| v[0][0] > 0.),
        "native preview did not draw: {evidence:?}"
    );
    Ok(())
}
fn shot(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    h.update(cx,|app,_,cx|{
        let g=app.shared.lock().unwrap();let m=&g.appearance_workspace;
        let theme=cx.global::<ActiveThemeState>();
        let marks=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({"hidden":true,"part":m.active_part,"source":m.selected_preset_id,"previewTone":m.tone,"appliedTone":theme.tone,"camera":m.camera,"dirty":m.dirty,"error":m.source_error,"pendingLeave":m.pending_leave,"menu":m.open_dropdown,"workshopTool":format!("{:?}",m.workshop_tool),"preview":marks.get("appearance-native-state"),"stage":marks.get("appearance-preview-stage"),"marks":marks.iter().filter(|(k,_)|k.starts_with("appearance-")).collect::<std::collections::BTreeMap<_,_>>()}))?)?;
        anyhow::ensure!(m.source_error.is_empty() || name.contains("save-failed"),"{name}: {}",m.source_error);
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
async fn action(h: H, event: AppEvent, cx: &mut AsyncApp) -> anyhow::Result<()> {
    // Enter through the same event queue as actual controls. Calling the large
    // controller directly from this whole-scenario async frame nests its stack.
    h.update(cx, |app, _, _| push_event(&app.event_queue, event))?;
    settle(h, cx).await
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    if std::env::var_os("TWILIGHT_GPUI_HOME_SHORTCUTS").is_some()
        || std::env::var_os("TWILIGHT_GPUI_HOME_RECENT").is_some()
        || std::env::var_os("TWILIGHT_GPUI_HOME_LOWER").is_some()
        || std::env::var_os("TWILIGHT_GPUI_HOME_DENSITY").is_some()
        || std::env::var_os("TWILIGHT_GPUI_STANDARD_PLAYER").is_some()
        || std::env::var_os("TWILIGHT_GPUI_PLAYING_CHROME").is_some()
        || std::env::var_os("TWILIGHT_GPUI_PLAYING_BACKGROUND").is_some()
        || std::env::var_os("TWILIGHT_GPUI_PLAYING_CSS_CASES").is_some()
        || std::env::var_os("TWILIGHT_GPUI_TITLEBAR_CSS_CASES").is_some()
        || std::env::var_os("TWILIGHT_GPUI_STREAMING_CSS_CASES").is_some()
        || std::env::var_os("TWILIGHT_GPUI_COLLECTION_CSS_CASES").is_some()
        || std::env::var_os("TWILIGHT_GPUI_ARTIST_CSS_CASES").is_some()
        || std::env::var_os("TWILIGHT_GPUI_GENRE_CSS_CASES").is_some()
        || std::env::var_os("TWILIGHT_GPUI_PLAYLIST_CSS_CASES").is_some()
        || std::env::var_os("TWILIGHT_GPUI_PLAYING_LYRICS_CSS_CASES").is_some()
        || std::env::var_os("TWILIGHT_GPUI_STUDIO_LIBRARY_CSS").is_some()
        || std::env::var_os("TWILIGHT_GPUI_STUDIO_HOME_CSS").is_some()
        || std::env::var_os("TWILIGHT_GPUI_HOME_TRANSPORT_CSS").is_some()
        || std::env::var_os("TWILIGHT_GPUI_HOME_SHELVES_CSS").is_some()
        || std::env::var_os("TWILIGHT_GPUI_ARCHIVE_CSS").is_some()
        || std::env::var_os("TWILIGHT_GPUI_STUDIO_ALBUM_CSS").is_some()
        || std::env::var_os("TWILIGHT_GPUI_STUDIO_MEDIA_CSS").is_some() {
        // Container queries share this seed through the separate branch below.
        // Shares the original home fixture and date; only the exercised controls differ.
        unsafe {std::env::set_var("TWILIGHT_GPUI_HOME_COPY","1");}
    }
    if std::env::var_os("TWILIGHT_GPUI_STUDIO_CONTAINER_CSS").is_some(){unsafe{std::env::set_var("TWILIGHT_GPUI_HOME_COPY","1");}}
    eprintln!(
        "appearance probe: entry; app={} model={} theme={} bytes",
        std::mem::size_of::<TwilightDesktopApp>(),
        std::mem::size_of::<AppearanceWorkspaceModel>(),
        std::mem::size_of::<ActiveThemeState>()
    );
    let restart = std::env::var_os("TWILIGHT_GPUI_STUDIO_RESTART").is_some();
    if restart {
        anyhow::ensure!(out.join("03-home.json").is_file() && out.join("profile").is_dir());
    } else {
        fs::create_dir(&out)?;
    }
    let profile = out.join("profile");
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        if std::env::var_os("TWILIGHT_GPUI_STUDIO_SCENES").is_some() || std::env::var_os("TWILIGHT_GPUI_STUDIO_TOOLBAR").is_some()
            || std::env::var_os("TWILIGHT_GPUI_STUDIO_BACKGROUND_CSS").is_some() || std::env::var_os("TWILIGHT_GPUI_STUDIO_SHELL_CSS").is_some()
            || std::env::var_os("TWILIGHT_GPUI_HOME_COPY").is_some()
            || std::env::var_os("TWILIGHT_GPUI_STUDIO_CARD_BACKGROUND_CSS").is_some() {
            std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        }
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    eprintln!("appearance probe: preparing isolated runtime");
    let seeded = std::env::var_os("TWILIGHT_GPUI_SEEK_DETAILS").is_some() || std::env::var_os("TWILIGHT_GPUI_CAMERA_CHECK").is_some()
        || std::env::var_os("TWILIGHT_GPUI_STUDIO_TEP_LIBRARY").is_some()
        || std::env::var_os("TWILIGHT_GPUI_STUDIO_BACKGROUND_CSS").is_some()
        || std::env::var_os("TWILIGHT_GPUI_STUDIO_SHELL_CSS").is_some()
        || std::env::var_os("TWILIGHT_GPUI_HOME_COPY").is_some()
        || std::env::var_os("TWILIGHT_GPUI_STUDIO_CARD_BACKGROUND_CSS").is_some();
    let io = seeded.then(tokio::runtime::Runtime::new).transpose()?;
    let rt=if let Some(io) = &io {
        super::builtins_probe::init(&profile,ThemeMode::Light,restart,io)?
    }else{
        let mut config=twilight_core::TwilightRuntimeConfig::isolated(profile,None);
        if let Some(source)=std::env::var_os("TWILIGHT_GPUI_OFFLINE_SOURCE") {
            config.paths.legacy_userdata_dir=Some(source.into()); config.legacy_sync_on_boot=true;
        }
        TwilightRuntime::new(config)?
    };
    eprintln!("appearance probe: isolated runtime ready");
    rt.app().update_settings(|s| {
        s.theme = ThemeMode::Light;
        s.onboarding_completed = true;
        s.watch_library = false;
        s.smtc_enabled = false;
        s.software_volume = 0.;
        s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
        if std::env::var_os("TWILIGHT_GPUI_STUDIO_SCENES").is_some() || std::env::var_os("TWILIGHT_GPUI_STUDIO_TOOLBAR").is_some()
            || std::env::var_os("TWILIGHT_GPUI_STUDIO_BACKGROUND_CSS").is_some()
            || std::env::var_os("TWILIGHT_GPUI_HOME_COPY").is_some()
            || std::env::var_os("TWILIGHT_GPUI_STUDIO_CARD_BACKGROUND_CSS").is_some() {
            // The paired original fixture and its saved advanced project use the
            // default standard/theme bar. Other Studio probes retain their seed.
            s.player_bar = Some(json!({"mode":"standard","modeSource":"theme","visibility":"visible"}));
        } else if std::env::var_os("TWILIGHT_GPUI_CAMERA_CHECK").is_none(){s.player_bar = Some(json!({"mode":"compact","modeSource":"user","visibility":"visible"}));}
    })?;
    if std::env::var_os("TWILIGHT_GPUI_REMOTE_MANAGEMENT").is_some() || std::env::var_os("TWILIGHT_GPUI_MUSIC_FOCUS").is_some() {
        rt.app().update_settings(|s| {
            s.audio_device="48000/2".into();
            s.audio_processing.direct_mode=false;
        })?;
        rt.app().attach_native_engine(Arc::new(twilight_core::tae::Engine::new()?))?;
        rt.app().playback().apply_output_config(twilight_core::tae::OutputConfig {
            output:twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
            device_id:"48000/2".into(),
            ..Default::default()
        })?;
    }
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move |cx| {
        crate::fonts::register_bundled_fonts(cx).unwrap();
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        let session=SessionContext::new(Some(rt.clone()), None, Default::default());
        if std::env::var_os("TWILIGHT_GPUI_STREAMING_FIXTURE_DIR").is_some(){
            // builtins_probe::init awaited initialize_async and plugin activation.
            session.publish_initialized_registry(cx);
        }else{session.publish(cx);}
        let mut options = main_window_options(cx);
        options.show = false;
        options.focus = false;
        if std::env::var_os("TWILIGHT_GPUI_HTML_EXPERIENCE").is_some(){options.show=true;}
        if std::env::var_os("TWILIGHT_GPUI_HTML_MANUAL").is_some(){options.show=true;options.focus=true;}
        if std::env::var_os("TWILIGHT_GPUI_NETWORK_FORM").is_some()
            || std::env::var_os("TWILIGHT_GPUI_MUSIC_FOCUS").is_some()
            || std::env::var_os("TWILIGHT_GPUI_LIBRARY_HEALTH").is_some()
            || std::env::var_os("TWILIGHT_GPUI_REMOTE_MANAGEMENT").is_some()
            || std::env::var_os("TWILIGHT_GPUI_ABOUT_SUPPORT_UI").is_some()
            || std::env::var_os("TWILIGHT_GPUI_ZONES_PAGE").is_some()
            || std::env::var_os("TWILIGHT_GPUI_HOME_SHORTCUTS").is_some()
            || std::env::var_os("TWILIGHT_GPUI_HOME_RECENT").is_some()
            || std::env::var_os("TWILIGHT_GPUI_HOME_LOWER").is_some()
            || std::env::var_os("TWILIGHT_GPUI_HOME_SHELVES_CSS").is_some()
            || std::env::var_os("TWILIGHT_GPUI_ARCHIVE_CSS").is_some()
            || std::env::var_os("TWILIGHT_GPUI_HOME_DENSITY").is_some()
            || std::env::var_os("TWILIGHT_GPUI_STANDARD_PLAYER").is_some()
            || std::env::var_os("TWILIGHT_GPUI_PLAYING_CHROME").is_some()
            || std::env::var_os("TWILIGHT_GPUI_PLAYING_BACKGROUND").is_some()
            || std::env::var_os("TWILIGHT_GPUI_PLAYING_CSS_CASES").is_some()
            || std::env::var_os("TWILIGHT_GPUI_TITLEBAR_CSS_CASES").is_some()
            || std::env::var_os("TWILIGHT_GPUI_STREAMING_CSS_CASES").is_some()
            || std::env::var_os("TWILIGHT_GPUI_COLLECTION_CSS_CASES").is_some()
            || std::env::var_os("TWILIGHT_GPUI_ARTIST_CSS_CASES").is_some()
            || std::env::var_os("TWILIGHT_GPUI_GENRE_CSS_CASES").is_some()
            || std::env::var_os("TWILIGHT_GPUI_PLAYLIST_CSS_CASES").is_some()
            || std::env::var_os("TWILIGHT_GPUI_PLAYING_LYRICS_CSS_CASES").is_some()
            || std::env::var_os("TWILIGHT_GPUI_STUDIO_LIBRARY_CSS").is_some()
            || std::env::var_os("TWILIGHT_GPUI_STUDIO_ALBUM_CSS").is_some() {
            // Match the source's responsive fixture, independently of the desktop minimum.
            options.window_min_size = Some(gpui::size(px(320.), px(320.)));
        }
        // Match the production startup: construct the root before polling any large test future.
        eprintln!("appearance probe: opening hidden window");
        match cx.open_window_sync(options, |w, cx| {
            cx.new(|cx| TwilightDesktopApp::new(None, w, cx))
        }) {
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_HTML_EXPERIENCE").is_some()=>super::html_experience_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_ABOUT_MOTION").is_some()=>about_motion_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_APP_UPDATE_UI").is_some()=>app_update_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_ZONES_PAGE").is_some()=>super::zone_page_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_DSP_KNOB").is_some()=>super::dsp_knob_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_LIBRARY_HEALTH").is_some()=>super::library_health_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_REMOTE_MANAGEMENT").is_some()=>super::remote_management_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_MUSIC_FOCUS").is_some()=>super::music_focus_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_OFFLINE_SOURCE").is_some()=>super::offline_migration_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_ADVANCED_CSS").is_some()=>super::advanced_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_OPRA_MOTION").is_some()=>super::opra_motion_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_NETWORK_FORM").is_some()=>network_form_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_HOME_SHORTCUTS").is_some()=>home_shortcuts_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_HOME_RECENT").is_some()=>home_recent_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_HOME_LOWER").is_some()=>home_lower_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_HOME_DENSITY").is_some()=>home_density_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_SEEK_DETAILS").is_some()=>standard_seek_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STANDARD_PLAYER").is_some()=>standard_player_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_PLAYING_CSS_CASES").is_some()=>playing_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_TITLEBAR_CSS_CASES").is_some()=>titlebar_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STREAMING_CSS_CASES").is_some()=>streaming_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_COLLECTION_CSS_CASES").is_some()=>collection_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_ARTIST_CSS_CASES").is_some()=>artist_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_GENRE_CSS_CASES").is_some()=>genre_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_PLAYLIST_CSS_CASES").is_some()=>playlist_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_PLAYING_LYRICS_CSS_CASES").is_some()=>playing_lyrics_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_PLAYING_CHROME").is_some()=>playing_chrome_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_PLAYING_BACKGROUND").is_some()=>playing_background_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STUDIO_LIBRARY_CSS").is_some()=>library_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STUDIO_ALBUM_CSS").is_some()=>album_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STUDIO_HOME_CSS").is_some()=>home_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_HOME_SHELVES_CSS").is_some()=>home_shelves_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_ARCHIVE_CSS").is_some()=>archive_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_HOME_TRANSPORT_CSS").is_some()=>home_transport_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STUDIO_MEDIA_CSS").is_some()=>media_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STUDIO_CONTAINER_CSS").is_some()=>container_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_HOME_COPY").is_some()=>home_copy_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STUDIO_CARD_BACKGROUND_CSS").is_some()=>card_background_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STUDIO_SHELL_CSS").is_some()=>shell_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STUDIO_BACKGROUND_CSS").is_some()=>background_css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_NATIVE_CSS").is_some()=>css_probe::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_CAMERA_CHECK").is_some()=>camera::start(h,rt,out,done,cx),
            Ok(h) if std::env::var_os("TWILIGHT_GPUI_STUDIO_TRIAL").is_some()=>trial::start(h,rt,out,done,cx),
            Ok(h) => exercise(h, rt, out, done, cx),
            Err(error) => {
                *done.lock().unwrap() = Some(Err(error));
                cx.quit();
            }
        }
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("appearance probe unfinished"))?
}

async fn exercise_nova_leave(h: H, rt: &TwilightRuntime, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let back = |app: &mut TwilightDesktopApp, w: &mut Window, cx: &mut Context<TwilightDesktopApp>| {
        app.handle_shell_action(ShellAction::NavigateBack, w, cx);
    };
    let nova = |app: &mut TwilightDesktopApp, _: &mut Window, _: &mut Context<TwilightDesktopApp>| {
        app.shared.lock().unwrap().nova_studio_shown()
    };
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, nova)?, "expected the Nova editor on entry");
    h.update(cx, back)?;
    anyhow::ensure!(h.update(cx, |a, _, _| a.shared.lock().unwrap().active_tool.is_none())?, "clean exit blocked");
    h.update(cx, |a, _, cx| {
        a.set_active_tool(Some(TitleBarTool::Appearance), cx);
        let studio = a.shared.lock().unwrap().nova_studio.clone().unwrap();
        studio.update(cx, |s, cx| s.open_classic(false, cx));
    })?;
    action(h, AppEvent::AppearanceDomainEvent(appearance_controller::Event::SetToken(
        ThemeTone::PureWhite, "color.primary.500".into(), "#a43e6d".into(),
    )), cx).await?;
    let path = rt.app().paths().data_dir.join("appearance-recovery.json");
    let recovery = fs::read(&path)?;
    cx.update(|cx| {
        let open = cx.global::<twilight_ui::nova::OpenNovaStudio>().0.clone();
        open(cx);
    });
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, nova)?, "draft did not return to Nova");
    shot(h, out, "01-nova-draft", cx)?;
    h.update(cx, back)?;
    frame(h, cx).await?;
    shot(h, out, "02-leave-prompt", cx)?;
    click(h, "theme-switch-cancel", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |a, _, _| {
        let g = a.shared.lock().unwrap();
        g.active_tool == Some(TitleBarTool::Appearance) && !g.nova_studio_shown()
            && g.appearance_workspace.dirty && !g.appearance_workspace.pending_leave
    })? && fs::read(&path)? == recovery, "cancel lost the editable draft");
    h.update(cx, |a, _, cx| a.handle_appearance_domain_event(appearance_controller::Event::ToggleFullPreview(true), cx))?;
    frame(h, cx).await?;
    h.update(cx, |a, _, cx| a.set_active_tool(Some(TitleBarTool::Settings), cx))?;
    frame(h, cx).await?;
    click(h, "theme-switch-discard", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |a, _, _| a.shared.lock().unwrap().active_tool == Some(TitleBarTool::Settings))?
        && !path.exists(), "discard did not resume Settings from full preview");

    // Restore the file from the first edit, as on the next launch after an interruption.
    fs::write(path.with_extension("json.bak"), &recovery)?;
    fs::write(&path, recovery)?;
    h.update(cx, |a, _, cx| a.set_active_tool(Some(TitleBarTool::Appearance), cx))?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, nova)? && h.update(cx, |a, _, _| a.shared.lock().unwrap().appearance_workspace.dirty)?);
    h.update(cx, back)?;
    frame(h, cx).await?;
    shot(h, out, "03-recovered-prompt", cx)?;
    click(h, "theme-switch-discard", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |a, _, _| a.shared.lock().unwrap().active_tool.is_none())?
        && !path.exists() && !path.with_extension("json.bak").exists(), "recovered draft blocked Back");
    shot(h, out, "04-returned", cx)?;
    Ok(())
}

fn exercise(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move|cx| {
        let run=async {
                eprintln!("appearance probe: main window opened");
                h.update(cx,|app,_,cx|{
                    eprintln!("appearance probe: hydrated");
                    app.shared.lock().unwrap().draft_bar.update(cx,|b,_|b.reload());
                    {let mut g=app.shared.lock().unwrap();g.appearance_workspace.active_tab=AppearanceWorkspaceTab::Studio;g.appearance_workspace.active_part=AppearancePartId::Overview;g.bar_preview=g.draft_bar.read(cx).value.clone();}
                    app.set_active_tool(Some(TitleBarTool::Appearance),cx);
                })?;
                let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
                cx.background_executor().spawn(async move{super::settings_navigation_probe::size_hidden(hwnd,1264,727)}).await?;
                eprintln!("appearance probe: main window sized");
                if std::env::var_os("TWILIGHT_GPUI_NOVA_LEAVE").is_some() {
                    exercise_nova_leave(h, &rt, &out, cx).await?;
                    cx.update_window(h.into(), |_, w, _| w.remove_window())?;
                    rt.app().prepare_shutdown()?;
                    return Ok(());
                }
                if std::env::var_os("TWILIGHT_GPUI_STUDIO_RESTART").is_some() {
                    h.update(cx, |app, _, cx| app.set_active_tool(None, cx))?;
                    for _ in 0..4 { frame(h, cx).await?; }
                    let active = rt.app().settings().snapshot().active_theme;
                    let runtime = appearance_controller::load_selected_workshop(&rt.app().paths().data_dir, &active)
                        .ok_or_else(|| anyhow::anyhow!("applied theme missing after restart"))?;
                    let id = cx.update(|cx| cx.global::<ActiveThemeState>().playback_theme()
                        .workshop_runtime.as_ref().map(|ws| ws.project_id.clone()));
                    anyhow::ensure!(id.as_ref() == Some(&runtime.project_id), "theme not active after restart");
                    shot(h, &out, "04-restarted", cx)?;
                    h.update(cx, |app, _, cx| app.set_active_tool(Some(TitleBarTool::Settings), cx))?;
                    frame(h, cx).await?;
                    frame(h, cx).await?;
                    shot(h, &out, "05-settings", cx)?;
                    cx.update_window(h.into(), |_, w, _| w.remove_window())?;
                    rt.app().prepare_shutdown()?;
                    return Ok(());
                }
                if std::env::var_os("TWILIGHT_GPUI_STUDIO_TEP").is_some() {
                    frame(h, cx).await?;
                    shot(h, &out, "00-entry", cx)?;
                    h.update(cx, |app, _, cx| {
                        let studio = app.shared.lock().unwrap().nova_studio.clone();
                        if let Some(studio) = studio {
                            studio.update(cx, |studio, cx| studio.open_classic(false, cx));
                        }
                    })?;
                }
                if let Err(error)=settle(h,cx).await {
                    let _ = shot(h,&out,"failure-startup",cx);
                    return Err(error);
                }
                shot(h,&out,"00-default-overview",cx)?;
                if let Some(source) = std::env::var_os("TWILIGHT_GPUI_STUDIO_TEP") {
                    exercise_theme_package(h, &rt, &out, source.into(), cx).await?;
                    cx.update_window(h.into(), |_, w, _| w.remove_window())?;
                    rt.app().prepare_shutdown()?;
                    return Ok(());
                }
                if let Ok(source)=std::env::var("TWILIGHT_GPUI_STUDIO_ASSETS") {
                    let preset=match source.as_str(){"default"=>"twilight-echo-default","paper"=>"paper-light",_=>anyhow::bail!("unknown asset preview preset")};
                    let key=format!("preset:builtin:{preset}");
                    action(h,AppEvent::AppearancePreset(key.clone()),cx).await?;
                    preview_assets(h,&rt,&out,cx).await?;
                    anyhow::ensure!(h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.selected_preset_id==key)?);
                    fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"preset":key,"hidden":true,"skin":"background://probe.png","icon":"navigation.home"}))?)?;
                    cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
                    return Ok(());
                }
                let before=serde_json::to_value(rt.app().settings().snapshot())?;
                action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Adjust),cx).await?;
                for (index, tool) in ["Project","Layers","Assets","Parameters","Css","Skin"].into_iter().enumerate() {
                    eprintln!("appearance probe: open {tool}");
                    click(h,"appearance-workspace-opts-trigger",cx)?;settle(h,cx).await?;
                    if !h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.open_dropdown.as_deref()==Some("theme-options"))? {
                        shot(h,&out,&format!("error-menu-{tool}"),cx)?;
                        anyhow::bail!("theme-options did not open for {tool}");
                    }
                    click(h,"appearance-workspace-tab-Workshop",cx)?;settle(h,cx).await?;
                    click(h,&format!("appearance-workspace-advanced-{tool}"),cx)?;settle(h,cx).await?;
                    anyhow::ensure!(h.update(cx,|a,_,_|{let g=a.shared.lock().unwrap();format!("{:?}",g.appearance_workspace.workshop_tool)==format!("Some({tool})")})?,"menu did not open {tool}");
                    shot(h,&out,&format!("advanced-{index:02}-{}",tool.to_ascii_lowercase()),cx)?;
                    click(h,"appearance-workspace-ws-close",cx)?;settle(h,cx).await?;
                    anyhow::ensure!(h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop_tool.is_none())?);
                    if h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.open_dropdown.is_some())? {
                        shot(h,&out,&format!("error-close-{tool}"),cx)?;
                        anyhow::bail!("closing {tool} activated the underlying menu");
                    }
                }
                anyhow::ensure!(serde_json::to_value(rt.app().settings().snapshot())?==before,"opening advanced panels wrote daily settings");
                h.update(cx,|a,_,cx|a.set_active_tool(Some(TitleBarTool::Settings),cx))?;frame(h,cx).await?;
                h.update(cx,|a,_,cx|a.set_active_tool(Some(TitleBarTool::Appearance),cx))?;settle(h,cx).await?;
                anyhow::ensure!(h.update(cx,|a,_,_|!a.shared.lock().unwrap().appearance_workspace.dirty)?,"reopening after saved Workshop leaked its pending-apply flag");
                action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Studio),cx).await?;
                action(h,AppEvent::AppearancePart(AppearancePartId::Overview),cx).await?;
                action(h,AppEvent::AppearanceTone(ThemeTone::Dark),cx).await?;shot(h,&out,"01-dark-preview",cx)?;
                anyhow::ensure!(serde_json::to_value(rt.app().settings().snapshot())?==before,"tone preview persisted settings");
                anyhow::ensure!(cx.update(|cx|cx.global::<ActiveThemeState>().tone)==ThemeTone::PureWhite,"preview changed application tone");
                action(h,AppEvent::AppearanceTone(ThemeTone::PureWhite),cx).await?;
                for part in [AppearancePartId::InnerPanel,AppearancePartId::Navigation,AppearancePartId::PlayerBar,AppearancePartId::Card,AppearancePartId::GlobalFont,AppearancePartId::AppearanceTheme,AppearancePartId::PlayerPage] {
                    click(h,&format!("appearance-dock-part-{}",part.meta().key),cx)?;settle(h,cx).await?;
                    shot(h,&out,&format!("02-part-{}",part.meta().key),cx)?;
                }
                action(h,AppEvent::AppearancePart(AppearancePartId::Overview),cx).await?;
                for preset in twilight_theme::BUILT_IN_THEME_PRESETS.iter() {
                    eprintln!("appearance probe: selecting {}", preset.id);
                    action(h,AppEvent::AppearancePreset(twilight_ui::workspaces::appearance_workspace::builtin_preset_source_key(&preset.id)),cx).await?;
                    anyhow::ensure!(h.update(cx,|a,_,_|{let g=a.shared.lock().unwrap();g.appearance_workspace.selected_preset_id==format!("preset:{}",preset.id)&&g.appearance_workspace.pending_builtin_source.is_none()})?,"{} was not selected",preset.id);
                    shot(h,&out,&format!("03-preset-{}",preset.id.replace(':',"-")),cx)?;
                    action(h,AppEvent::AppearanceTone(ThemeTone::Dark),cx).await?;
                    shot(h,&out,&format!("03-preset-{}-dark",preset.id.replace(':',"-")),cx)?;
                    action(h,AppEvent::AppearanceTone(ThemeTone::PureWhite),cx).await?;
                }
                action(h,AppEvent::BarDiscard,cx).await?;
                let draws=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements["appearance-native-state"][0][0]);
                action(h,AppEvent::AppearanceCamera(AppearanceCameraPose{yaw_deg:-35.,pitch_deg:19.,zoom:0.9,spacing_px:56.,exploded_3d:true}),cx).await?;shot(h,&out,"04-three-dimensional",cx)?;
                let after=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements["appearance-native-state"][0][0]);
                anyhow::ensure!(draws==after,"camera redrew native source scene");
                action(h,AppEvent::AppearanceCamera(Default::default()),cx).await?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::SetToken(ThemeTone::PureWhite,"color.primary.500".into(),"#a43e6d".into())),cx).await?;
                click(h,"appearance-undo",cx)?;settle(h,cx).await?;
                anyhow::ensure!(!h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.dirty)?,"undo baseline stayed dirty");
                click(h,"appearance-redo",cx)?;settle(h,cx).await?;shot(h,&out,"05-edited-redo",cx)?;
                h.update(cx,|a,_,cx|a.set_active_tool(Some(TitleBarTool::Settings),cx))?;settle(h,cx).await?;
                anyhow::ensure!(h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.pending_leave)?);
                shot(h,&out,"06-leave-guard",cx)?;
                click(h,"theme-switch-cancel",cx)?;settle(h,cx).await?;
                click(h,"appearance-save",cx)?;settle(h,cx).await?;
                let saved=h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.selected_preset_id.clone())?;
                anyhow::ensure!(saved.starts_with("profile:"));shot(h,&out,"07-applied",cx)?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::SetToken(ThemeTone::PureWhite,"color.primary.500".into(),"#517e4a".into())),cx).await?;
                click(h,"appearance-save",cx)?;settle(h,cx).await?;
                anyhow::ensure!(saved==h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.selected_preset_id.clone())?,"second apply forked profile again");
                h.update(cx,|a,_,cx|a.set_active_tool(Some(TitleBarTool::Settings),cx))?;frame(h,cx).await?;
                h.update(cx,|a,_,cx|a.set_active_tool(Some(TitleBarTool::Appearance),cx))?;settle(h,cx).await?;shot(h,&out,"08-reopened",cx)?;
                // An existing confirmed profile survives a failed atomic theme save.
                let previous=serde_json::to_value(rt.app().settings().snapshot())?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::SetToken(ThemeTone::PureWhite,"color.primary.500".into(),"#b65e46".into())),cx).await?;
                let library=rt.app().paths().data_dir.join("theme-library.json");
                let parked=rt.app().paths().data_dir.join("theme-library.probe-preserved.json");
                fs::rename(&library,&parked)?;fs::create_dir(&library)?;
                click(h,"appearance-save",cx)?;settle(h,cx).await?;
                anyhow::ensure!(h.update(cx,|a,_,_|{let shared=a.shared.lock().unwrap();shared.appearance_workspace.dirty&&!shared.appearance_workspace.source_error.is_empty()})?,"failed save dropped draft");
                anyhow::ensure!(serde_json::to_value(rt.app().settings().snapshot())?==previous,"failed save changed confirmed settings");
                shot(h,&out,"09-save-failed",cx)?;
                fs::remove_dir(&library)?;fs::rename(&parked,&library)?;
                action(h,AppEvent::BarDiscard,cx).await?;
                // A source switch prompts once, preserves the draft on cancel and resets history on accept.
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::SetToken(ThemeTone::Dark,"color.primary.500".into(),"#e2b4dd".into())),cx).await?;
                action(h,AppEvent::AppearancePreset("preset:builtin:paper-light".into()),cx).await?;
                anyhow::ensure!(h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.pending_builtin_source.is_some())?);
                shot(h,&out,"10-source-guard",cx)?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::ResolveSourceSwitch(false)),cx).await?;
                anyhow::ensure!(h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.dirty)?);
                action(h,AppEvent::AppearancePreset("preset:builtin:paper-light".into()),cx).await?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::ResolveSourceSwitch(true)),cx).await?;
                anyhow::ensure!(h.update(cx,|a,_,_|{let shared=a.shared.lock().unwrap();!shared.appearance_workspace.dirty&&!shared.appearance_workspace.can_undo})?,"new source inherited dirty history");
                // Draft copy/rename never appear in the persisted theme library before Apply.
                let stored=fs::read(&library)?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::DuplicateProfile),cx).await?;
                let duplicate=h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.selected_profile.as_ref().unwrap().id.clone())?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::RenameProfile(duplicate.clone(),"未应用副本".into())),cx).await?;
                anyhow::ensure!(fs::read(&library)?==stored);
                shot(h,&out,"11-copy-draft",cx)?;
                action(h,AppEvent::BarDiscard,cx).await?;
                let asset_dir=preview_assets(h,&rt,&out,cx).await?;
                let asset_bytes=fs::read(asset_dir.join("probe.png"))?;
                let archive=h.update(cx,|a,_,_|{
                    let g=a.shared.lock().unwrap();let m=&g.appearance_workspace;
                    let mut p=m.selected_profile.clone().unwrap();
                    p.appearance_layers=Some(m.layers.clone());
                    p.icon_bindings=Some(m.studio_icon_bindings.clone());
                    p.asset_bindings=Some(twilight_theme::ThemeAssetBindings{app_background:Some("probe-icon".into()),..Default::default()});
                    p
                })?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::ThemeImported(Ok(appearance_controller::ThemeImportPayload::UserArchive{profile:archive,assets:vec![("icons/probe.png".into(),asset_bytes.clone())]}))),cx).await?;
                let imported_id=h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.selected_profile.as_ref().unwrap().id.clone())?;
                let profile_icons=rt.app().paths().data_dir.join("theme-assets").join(imported_id).join("icons");
                fs::remove_file(asset_dir.join("probe.png"))?;
                let confirmed_before_asset=fs::read(&library)?;
                fs::rename(profile_icons.join("probe.png"),profile_icons.join("parked.png"))?;
                click(h,"appearance-save",cx)?;settle(h,cx).await?;
                anyhow::ensure!(h.update(cx,|a,_,_|{let g=a.shared.lock().unwrap(); g.appearance_workspace.dirty && g.appearance_workspace.source_error.contains("probe.png")})?, "missing bound app background accepted");
                anyhow::ensure!(fs::read(&library)?==confirmed_before_asset,"missing background published new selection");
                shot(h,&out,"14-asset-save-failed",cx)?;
                fs::rename(profile_icons.join("parked.png"),profile_icons.join("probe.png"))?;
                click(h,"appearance-save",cx)?;settle(h,cx).await?;
                let saved_assets: twilight_theme::ThemeLibraryDocument=serde_json::from_slice(&fs::read(&library)?)?;
                let twilight_theme::ThemeSelection::User{id:asset_profile}=&saved_assets.active_theme else {anyhow::bail!("asset theme did not fork")};
                let profile=saved_assets.profiles.iter().find(|p|p.id==*asset_profile).unwrap();
                anyhow::ensure!(profile.icon_bindings.as_ref().and_then(|b|b.get(&twilight_theme::ThemeIconSlot::NavigationHome)).is_some_and(|v|v=="probe-icon"));
                let imported=rt.app().paths().data_dir.join("theme-assets").join(asset_profile).join("icons/probe.png");
                anyhow::ensure!(fs::read(&imported)?==asset_bytes, "applied profile does not own the imported icon");
                anyhow::ensure!(rt.app().settings().snapshot().appearance_layers.scopes[&twilight_theme::AppearanceLayerScope::InnerPanel].light.skin.image=="background://probe.png");
                shot(h,&out,"15-asset-save-retried",cx)?;
                action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx).await?;
                let project_id=h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.id.clone())?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopUpdateMeta("独立草稿".into(),"测试作者".into(),"1.2.0".into(),"保存项目不会应用主题".into())),cx).await?;
                let project_path=rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{project_id}.json"));
                for _ in 0..18 {
                    if fs::read(&project_path).ok().and_then(|v|serde_json::from_slice::<serde_json::Value>(&v).ok()).is_some_and(|p|p["name"]=="独立草稿") {break}
                    cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                    frame(h,cx).await?;
                }
                let advanced:serde_json::Value=serde_json::from_slice(&fs::read(project_path)?)?;
                anyhow::ensure!(advanced["name"]=="独立草稿" && advanced["version"]=="1.2.0","workshop autosave did not reach disk");
                anyhow::ensure!(!rt.app().paths().data_dir.join("theme-workshop/active-project.json").exists(),"project autosave activated the workshop");
                shot(h,&out,"16-workshop-autosaved",cx)?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopTool(Some(twilight_ui::workspaces::appearance_workspace::WorkshopTool::Project))),cx).await?;
                click(h,"appearance-workshop-project-duplicate",cx)?;settle(h,cx).await?;
                let copy_id=h.update(cx,|a,_,_|a.shared.lock().unwrap().appearance_workspace.workshop.project.id.clone())?;
                anyhow::ensure!(copy_id!=project_id);
                let copied_file=rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{copy_id}.json"));
                anyhow::ensure!(copied_file.is_file());
                click(h,"appearance-workshop-project-delete",cx)?;settle(h,cx).await?;shot(h,&out,"17-project-delete-confirm",cx)?;
                click(h,"workshop-delete-cancel",cx)?;settle(h,cx).await?;anyhow::ensure!(copied_file.is_file());
                click(h,"appearance-workshop-project-delete",cx)?;settle(h,cx).await?;
                click(h,"workshop-delete-confirm",cx)?;settle(h,cx).await?;anyhow::ensure!(!copied_file.exists()&&!copied_file.with_extension("json.bak").exists());
                action(h,AppEvent::AppearancePreset(format!("workshop:{project_id}")),cx).await?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopUpdateMeta("".into(),"测试作者".into(),"1.2.0".into(),"保存项目不会应用主题".into())),cx).await?;
                h.update(cx,|a,_,cx|a.set_active_tool(Some(TitleBarTool::Settings),cx))?;settle(h,cx).await?;
                anyhow::ensure!(h.update(cx,|a,_,_|{let g=a.shared.lock().unwrap();g.active_tool==Some(TitleBarTool::Appearance)&&g.appearance_workspace.source_error.starts_with("保存项目失败")})?,"failed project save allowed navigation");
                shot(h,&out,"18-workshop-save-failed",cx)?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopUpdateMeta("独立草稿".into(),"测试作者".into(),"1.2.0".into(),"保存项目不会应用主题".into())),cx).await?;
                action(h,AppEvent::AppearanceDomainEvent(appearance_controller::Event::WorkshopSaveNow),cx).await?;shot(h,&out,"19-workshop-retry",cx)?;
                h.update(cx,|a,_,cx|a.set_active_tool(Some(TitleBarTool::Settings),cx))?;frame(h,cx).await?;
                anyhow::ensure!(h.update(cx,|a,_,_|{let g=a.shared.lock().unwrap();g.active_tool==Some(TitleBarTool::Settings)&&!g.appearance_workspace.pending_leave})?,"saved workshop prompted to discard");
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"presetCount":7,"bothTones":true,"failedSaveKeepsDraft":true,"missingAssetRejectAndRetry":true,"profileOwnsIcon":true,"lightSkinPersisted":true,"workshopAutosavedRevision":advanced["revision"],"workshopLeaveWithoutApplying":true,"sourceGuard":true,"copyStaysDraft":true,"toneSettingsWrites":0,"globalToneUnchanged":true,"cameraSourceDrawsUnchanged":true,"undoRedo":true,"leaveCancel":true,"sameProfileSecondApply":true,"savedSource":saved}))?)?;
                cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
                Ok::<_,anyhow::Error>(())
            }.await;
            *done.lock().unwrap()=Some(run);cx.update(|cx|cx.quit());
        }).detach();
}

async fn exercise_theme_package(
    h: H, rt: &TwilightRuntime, out: &Path, path: PathBuf, cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let start = std::time::Instant::now();
    let package = cx.background_executor().spawn(async move {
        appearance_controller::read_theme_package(&path)
    }).await.map_err(anyhow::Error::msg)?;
    eprintln!("theme package read: {:?}", start.elapsed());
    let event = appearance_controller::Event::ThemeImported(Ok(package));
    action(h, AppEvent::AppearanceDomainEvent(event), cx).await?;
    eprintln!("theme preview settled: {:?}", start.elapsed());
    shot(h, out, "01-imported", cx)?;
    let id = h.update(cx, |app, _, _| {
        let shared = app.shared.lock().unwrap();
        let m = &shared.appearance_workspace;
        anyhow::ensure!(m.active_tab == AppearanceWorkspaceTab::Workshop);
        anyhow::ensure!(m.workshop.can_finish(), "{:?}", m.workshop.diagnostics);
        Ok::<_, anyhow::Error>(m.workshop.project.id.clone())
    })??;
    let button = cx.update(|cx| cx.global::<twilight_ui::audit::NativeUiAudit>()
        .elements["appearance-save"][0]);
    eprintln!("workshop apply button: {button:?}");
    click(h, "appearance-save", cx)?;
    eprintln!("theme apply clicked: {:?}", start.elapsed());
    for _ in 0..40 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, _| {
            let shared = app.shared.lock().unwrap();
            let m = &shared.appearance_workspace;
            anyhow::ensure!(m.source_error.is_empty(), "{}", m.source_error);
            Ok::<_, anyhow::Error>(m.workshop_applied_id.as_ref() == Some(&id))
        })?? { break; }
    }
    eprintln!("theme apply settled: {:?}", start.elapsed());
    anyhow::ensure!(h.update(cx, |app, _, _| app.shared.lock().unwrap().appearance_workspace.workshop_applied_id.as_ref() == Some(&id))?, "theme apply timed out");
    shot(h, out, "02-applied", cx)?;
    let active = rt.app().settings().snapshot().active_theme;
    let reloaded = appearance_controller::load_selected_workshop(&rt.app().paths().data_dir, &active)
        .ok_or_else(|| anyhow::anyhow!("applied theme missing after reload"))?;
    anyhow::ensure!(reloaded.project_id == id);
    h.update(cx, |app, _, cx| app.set_active_tool(None, cx))?;
    for _ in 0..4 { frame(h, cx).await?; }
    shot(h, out, "03-home", cx)?;
    eprintln!("theme returned home: {:?}", start.elapsed());
    if !h.update(cx, |app, _, cx| app.shell.read(cx).model.menu_open)? {
        super::live_route_probe::press(h, "tb-menu", false, cx).await?;
    }
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |app, _, cx| app.shell.read(cx).model.menu_open)?, "sidebar did not open");
    shot(h, out, "03-sidebar", cx)?;
    Ok(())
}

async fn preview_assets(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<PathBuf> {
    eprintln!("appearance probe: begin imported asset roundtrip");
    // Native image handles resolve through the same imported-asset event as the picker.
    let pixels = image::RgbaImage::from_fn(48, 48, |x, y| {
        if (x / 8 + y / 8) % 2 == 0 {
            image::Rgba([221, 39, 128, 255])
        } else {
            image::Rgba([45, 24, 112, 255])
        }
    });
    let asset_dir = rt
        .app()
        .paths()
        .data_dir
        .join("theme-assets/_staging/icons");
    fs::create_dir_all(&asset_dir)?;
    pixels.save(asset_dir.join("probe.png"))?;
    eprintln!("appearance probe: binding imported icon");
    action(
        h,
        AppEvent::AppearanceDomainEvent(appearance_controller::Event::IconAssetPicked(
            twilight_theme::ThemeIconSlot::NavigationHome,
            Ok(twilight_theme::ThemeAssetReference {
                id: "probe-icon".into(),
                path: "icons/probe.png".into(),
                r#type: twilight_theme::ThemeAssetType::Image,
            }),
        )),
        cx,
    )
    .await?;
    eprintln!("appearance probe: bound imported icon; selecting Navigation");
    action(
        h,
        AppEvent::AppearancePart(AppearancePartId::Navigation),
        cx,
    )
    .await?;
    shot(h, out, "12-custom-icon", cx)?;
    eprintln!("appearance probe: imported icon rendered; replacing skin");
    let bg_dir = rt.app().paths().data_dir.join("backgrounds");
    fs::create_dir_all(&bg_dir)?;
    pixels.save(bg_dir.join("probe.png"))?;
    let mut previous_skin = twilight_theme::AppearanceControlLayers::default_for(
        twilight_theme::AppearanceLayerTone::Light,
    );
    previous_skin.skin.scale = 150.;
    previous_skin.skin.opacity = 18.;
    previous_skin.skin.x = 72.;
    previous_skin.body.enabled = true;
    action(
        h,
        AppEvent::AppearanceDomainEvent(appearance_controller::Event::UpdateLayerScope(
            twilight_theme::AppearanceLayerScope::InnerPanel,
            twilight_theme::AppearanceLayerTone::Light,
            previous_skin,
        )),
        cx,
    )
    .await?;
    action(
        h,
        AppEvent::AppearanceDomainEvent(appearance_controller::Event::LayerSkinPicked(
            twilight_theme::AppearanceLayerScope::InnerPanel,
            twilight_theme::AppearanceLayerTone::Light,
            Ok("background://probe.png".into()),
        )),
        cx,
    )
    .await?;
    action(
        h,
        AppEvent::AppearancePart(AppearancePartId::InnerPanel),
        cx,
    )
    .await?;
    // Paper Light's opaque .main-content covers the skin in the original
    // preview. The original's transparent material exposes the same asset;
    // use that state to verify actual decoded pixels without dropping the
    // positive assertion or changing the production layer order.
    let paper_material = h.update(cx, |app, _, _| {
        let shared = app.shared.lock().unwrap();
        let model = &shared.appearance_workspace;
        (model.selected_preset_id == "preset:builtin:paper-light"
            && model.surface_material != twilight_theme::SurfaceMaterial::Transparent)
            .then_some(model.surface_material)
    })?;
    if paper_material.is_some() {
        shot(h, out, "13-paper-light-opaque", cx)?;
        action(
            h,
            AppEvent::AppearanceDomainEvent(appearance_controller::Event::SetSurfaceMaterial(
                twilight_theme::SurfaceMaterial::Transparent,
            )),
            cx,
        )
        .await?;
    }
    // The skin decodes asynchronously. Accept its painted checkerboard before
    // capturing the endpoint; two layout frames alone can still be blank.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        frame(h, cx).await?;
        let painted = cx.update_window(h.into(), |_, window, cx| {
            hidden(window)?;
            window.draw(cx).clear(cx);
            let stage = cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements.get("appearance-preview-stage")
                .and_then(|boxes| boxes.first()).copied()
                .ok_or_else(|| anyhow::anyhow!("skin preview stage absent"))?;
            let pixels = window.render_to_image()?;
            let x0 = stage[0].max(0.) as u32;
            let y0 = stage[1].max(0.) as u32;
            let x1 = ((stage[0] + stage[2]).max(0.) as u32).min(pixels.width());
            let y1 = ((stage[1] + stage[3]).max(0.) as u32).min(pixels.height());
            let mut count = 0;
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = pixels.get_pixel(x, y).0;
                    if p[0] > 140 && p[1] < 90 && p[2] > 80 && p[0] as f32 > p[2] as f32 * 1.2 {
                        count += 1;
                    }
                }
            }
            Ok::<_, anyhow::Error>(count)
        })??;
        if painted > 1024 { break; }
        if std::time::Instant::now() >= deadline {
            shot(h, out, "13-custom-skin-failed", cx)?;
            anyhow::bail!("skin checkerboard did not paint in the real preview ({painted} pixels)");
        }
    }
    shot(h, out, "13-custom-skin", cx)?;
    if let Some(material) = paper_material {
        action(
            h,
            AppEvent::AppearanceDomainEvent(appearance_controller::Event::SetSurfaceMaterial(material)),
            cx,
        )
        .await?;
    }
    anyhow::ensure!(
        h.update(cx, |a, _, _| {
            let g = a.shared.lock().unwrap();
            let current = &g.appearance_workspace.layers.scopes
                [&twilight_theme::AppearanceLayerScope::InnerPanel]
                .light;
            !current.body.enabled
                && current.skin.scale == 100.
                && current.skin.opacity == 100.
                && current.skin.x == 0.
        })?,
        "replacing an inner-panel skin kept old geometry/background"
    );
    Ok(asset_dir)
}
