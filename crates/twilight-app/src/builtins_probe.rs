//! The production Appearance source picker -> persisted selection -> restart and real sidebar/bar inputs.
//! Only hidden native targets, isolated SQLite, generated WAVs and the memory Bridge.
#[path="archive_controls_probe.rs"]
mod archive_controls;
#[path="home_queue_probe.rs"] mod home_queue;
#[path="home_signal_probe.rs"] mod home_signal;
#[cfg(feature="official-provider-tests")]
#[path="cast_segment_probe.rs"] mod cast_segment;
#[cfg(feature="official-provider-tests")]
#[path="cast_transport_probe.rs"] mod cast_transport;
#[path="hifi_bookmark_probe.rs"] mod hifi_bookmarks;
#[path="home_locator_probe.rs"] mod home_locator;
use super::lyrics_settings_probe::{frame, hidden};
use super::*;
use gpui::AsyncApp;
use serde_json::{Value, json};
use std::{io::Write, path::Path};
use twilight_core::twilight_db::{library, queue};
type H = WindowHandle<TwilightDesktopApp>;
#[path="../../twilight-core/tests/fixtures/discovery_audio.rs"]
mod streaming_fixture_audio;
pub(super) fn init(
    root: &Path,
    tone: ThemeMode,
    restart: bool,
    io: &tokio::runtime::Runtime,
) -> anyhow::Result<Arc<TwilightRuntime>> {
    init_with(root,tone,restart,io,|_| Ok(()))
}
pub(super) fn init_with(root:&Path,tone:ThemeMode,restart:bool,io:&tokio::runtime::Runtime,
    configure:impl FnOnce(&mut twilight_core::TwilightRuntimeConfig)->anyhow::Result<()>) -> anyhow::Result<Arc<TwilightRuntime>> {
    init_with_duration(root,tone,restart,io,None,configure)
}
pub(super) fn init_with_duration(
    root: &Path, tone: ThemeMode, restart: bool, io: &tokio::runtime::Runtime,
    first_track_secs: Option<u32>,
    configure: impl FnOnce(&mut twilight_core::TwilightRuntimeConfig) -> anyhow::Result<()>,
) -> anyhow::Result<Arc<TwilightRuntime>> {
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(root, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(root.join("absent"));
    if let Some(fixtures)=std::env::var_os("TWILIGHT_GPUI_STREAMING_FIXTURE_DIR") {
        cfg.plugins_dir=Some(PathBuf::from(fixtures));
        cfg.proxy=Some(io.block_on(streaming_fixture_audio::serve()).0);
    }
    configure(&mut cfg)?;
    let rt = TwilightRuntime::new(cfg)?;
    if !restart {
        io.block_on(rt.choose_metadata_setup(false))?;
        rt.app().update_settings(|s| {
            s.theme = tone;
            s.window_transparency=false;
            s.onboarding_completed = true;
            s.watch_library = false;
            s.online_lyrics_fallback = false;
            s.smtc_enabled = false;
            s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
            s.software_volume = 0.;
        })?;
    }
    let raw: Vec<(String, String, String, String, u32, u16, u32)> = serde_json::from_str(
        include_str!("../../../scripts/fixtures/catalog-table-tracks.json"),
    )?;
    if !restart {
        let archive_titles = std::env::var_os("TWILIGHT_GPUI_ARCHIVE_LONG_TITLES")
            .map(|_| serde_json::from_str::<Value>(
                include_str!("../../../scripts/fixtures/gpui-archive-long-titles.json"),
            ))
            .transpose()?;
        let mut rows = Vec::new();
        fs::create_dir_all(root.join("music"))?;
        for (i,(id, title, artist, album, hz, bits, secs)) in raw.iter().enumerate() {
            let secs = match id.as_str() {
                "a1" => first_track_secs.as_ref().unwrap_or(secs),
                "a2" if std::env::var_os("TWILIGHT_GPUI_LONG_RESUME").is_some() => &1260,
                _ => secs,
            };
            let file = root.join("music").join(format!("{id}.wav"));
            let channels:u16=if id=="a1" && std::env::var_os("TWILIGHT_GPUI_HOME_SIGNAL").is_some(){2}else{1};
            let stride = (*bits / 8) * channels;
            let bytes = hz * secs * u32::from(stride);
            let mut f = fs::File::create(&file)?;
            f.write_all(b"RIFF")?;
            f.write_all(&(bytes + 36).to_le_bytes())?;
            f.write_all(b"WAVEfmt ")?;
            f.write_all(&16_u32.to_le_bytes())?;
            f.write_all(&1u16.to_le_bytes())?;
            f.write_all(&channels.to_le_bytes())?;
            f.write_all(&hz.to_le_bytes())?;
            f.write_all(&(hz * u32::from(stride)).to_le_bytes())?;
            f.write_all(&stride.to_le_bytes())?;
            f.write_all(&bits.to_le_bytes())?;
            f.write_all(b"data")?;
            f.write_all(&bytes.to_le_bytes())?;
            if channels==2 && *bits==16 {
                let mut pcm=Vec::with_capacity(8*(*hz as usize)*4);
                for i in 0..8*hz { for freq in [440.,660.] {let sample=((i as f32*std::f32::consts::TAU*freq/(*hz as f32)).sin()*1450.).round() as i16;pcm.extend_from_slice(&sample.to_le_bytes());} }
                f.write_all(&pcm)?;
            }
            f.set_len(44 + u64::from(bytes))?;
            let title = archive_titles.as_ref()
                .filter(|titles| titles["trackId"].as_str() == Some(id.as_str()))
                .and_then(|titles| titles["title"].as_str())
                .unwrap_or(title);
            let album = archive_titles.as_ref()
                .filter(|titles| titles["albumName"].as_str() == Some(album.as_str()))
                .and_then(|titles| titles["album"].as_str())
                .unwrap_or(album);
            rows.push(library::TrackInput {
                id: id.clone(),
                added_at:1_764_057_600_000+i as i64,
                title: if id=="a5" && std::env::var_os("TWILIGHT_GPUI_HOME_QUEUE_CHECK").is_some(){"00 · Deliberately before Daybreak".into()}else{title.into()},
                artist: artist.clone(),
                album: album.into(),
                source: "local".into(),
                codec: "WAV".into(),
                duration: f64::from(*secs),
                sample_rate: Some(i64::from(*hz)),
                bits_per_sample: Some(i64::from(*bits)),
                file_path: file.to_string_lossy().into(),
                is_lossless: true,
                ..Default::default()
            });
        }
        library::upsert_tracks(rt.app().db(), &rows)?;
    }
    let eng = Arc::new(twilight_core::tae::Engine::new()?);
    rt.app().attach_native_engine(eng.clone())?;
    let audio = twilight_core::tae::OutputConfig {
        output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    eng.set_output_backend(&audio.output)?;
    eng.set_output_device(&audio.device_id)?;
    eng.set_output_config(&audio)?;
    rt.app().playback().apply_output_config(audio)?;
    anyhow::ensure!(
        eng.playback_info()?.output_info.actual_backend == "bridge-pcm"
            && rt
                .app()
                .playback()
                .native()
                .unwrap()
                .router
                .committed_config()
                .output
                .as_str()
                == "bridge-pcm"
    );
    // No playback or registration is performed on the desktop audio endpoint.
    let items = raw
        .iter()
        .map(|t| queue::QueueInsertItem {
            track_id: t.0.clone(),
            snapshot_json: None,
        })
        .collect::<Vec<_>>();
    rt.app().playback().load_tracks(
        &items,
        0,
        twilight_core::PlaybackOrderMode::ListLoop,
        "library",
        false,
    )?;
    if std::env::var_os("TWILIGHT_GPUI_STREAMING_FIXTURE_DIR").is_some() {
        io.block_on(rt.initialize_async())?;
        io.block_on(rt.set_plugin_enabled("com.example.meridian",true))?;
        rt.app().update_settings(|s|s.streaming_active_provider=if std::env::var_os("TWILIGHT_GPUI_STREAMING_PARTS").is_some(){"bili"}else{"meridian"}.into())?;
    }
    Ok(rt)
}
async fn press_suffix(h: H, suffix: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let ids = cx.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .keys()
            .filter(|k| k.ends_with(suffix))
            .cloned()
            .collect::<Vec<_>>()
    });
    anyhow::ensure!(ids.len() == 1, "expected one {suffix}, got {ids:?}");
    super::live_route_probe::press(h, &ids[0], false, cx).await
}
async fn settle_pointer(h:H,cx:&mut AsyncApp)->anyhow::Result<()>{
    cx.update_window(h.into(),|_,w,cx|{
        hidden(w)?;w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{
            position:gpui::point(px(630.),px(15.)),..Default::default()
        }),cx);Ok::<_,anyhow::Error>(())
    })??;frame(h,cx).await
}
fn snap(h: H, dir: &Path, kind: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx,|v,w,cx|{
        hidden(w)?;let sh=v.shell.read(cx);let t=cx.global::<ActiveThemeState>();let g=sh.resolve_geometry_with_theme(Some(t));
        let m=&v.local_pages.read(cx).model;let rt=v.runtime.as_ref().unwrap();let state=rt.app().playback().snapshot();
        let result=json!({"selection":t.selection,"saved":rt.app().settings().snapshot().active_theme,"tone":t.tone,"sidebarOpen":sh.model.menu_open,
        "hasBar":sh.model.window.has_player_bar,"contentLeftPadding":g.frame.content_left_padding,"side":g.side_menu.bounds,"bar":g.player_bar.bounds,"barMode":format!("{:?}",g.player_bar.presentation.mode),"titlebar":g.title_bar.bounds,"paper":g.content_rect,
        "current":state.window.as_ref().and_then(|q|q.current.as_ref().map(|c|&c.track_id)),"queueCount":state.window.as_ref().map(|q|q.queue.total),"active":sh.model.active_page_id,
        "tool":format!("{:?}",sh.model.active_tool),"homeCount":m.total_library_tracks,"addedFirst":m.added_tracks.first().map(|t|t.id.as_str()),"homeVariant":format!("{:?}",twilight_pages::local_pages::resolve_home_variant(m.home_page_mode,m.total_library_tracks,m.preset_id)),"controls":cx.global::<twilight_ui::audit::NativeUiAudit>().elements});
        w.render_to_image()?.save(dir.join(format!("{kind}.png")))?;fs::write(dir.join(format!("{kind}.json")),serde_json::to_vec_pretty(&result)?)?;Ok(result)
    })?
}
pub fn run(out: PathBuf, id: &str, restart: bool) -> anyhow::Result<()> {
    let slug = id.strip_prefix("builtin:").unwrap_or(id).to_owned();
    let id = format!("builtin:{slug}");
    let preset = BuiltInThemePresetId::from_str_id(&id)
        .ok_or_else(|| anyhow::anyhow!("unknown local preset {id}"))?;
    let tone = if std::env::var_os("TWILIGHT_GPUI_HOME_SIGNAL").is_some() || matches!(
        preset,
        BuiltInThemePresetId::PaperLight | BuiltInThemePresetId::ZenMinimal
    ) {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    let dir = out.join(&slug);
    fs::create_dir_all(&dir)?;
    let profile = out.join("profiles").join(&slug);
    if restart {
        anyhow::ensure!(profile.exists(), "apply first")
    } else {
        fs::create_dir_all(&profile)?;
    }
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = init(&profile, tone, restart, &io)?;
    let result = Arc::new(Mutex::new(None));
    let ret = result.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish(cx);
        cx.spawn(async move|cx|{let job=async{
            let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1264.),px(727.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
            frame(h,cx).await?;
            #[cfg(feature="official-provider-tests")]
            if std::env::var_os("TWILIGHT_GPUI_CAST_TRANSPORT").is_some(){cast_transport::run(h,&dir,&rt,cx).await?;return Ok(());}
            #[cfg(feature="official-provider-tests")]
            if std::env::var_os("TWILIGHT_GPUI_CAST_SEGMENT").is_some(){cast_segment::run(h,&dir,&rt,cx).await?;return Ok(());}
            if std::env::var_os("TWILIGHT_GPUI_BOOKMARK_OCCURRENCES").is_some() {
                hifi_bookmarks::run(h,&dir,&rt,cx).await?;
                return Ok(());
            }
            // The signal-card probe starts on its requested default theme; it does not
            // exercise the separate appearance-workshop theme picker.
            if !restart && std::env::var_os("TWILIGHT_GPUI_HOME_SIGNAL").is_none(){
                super::live_route_probe::press(h,"tb-appearance",false,cx).await?;
                if slug=="aurora-reference"{
                    let original=rt.app().settings().snapshot().active_theme;
                    press_suffix(h,"-surf-mat-通透",cx).await?;
                    anyhow::ensure!(h.update(cx,|v,_,_|v.shared.lock().unwrap().appearance_workspace.dirty)?,"material selection did not dirty draft");
                    press_suffix(h,"-source-trigger",cx).await?;press_suffix(h,&format!("-src-b-{id}"),cx).await?;
                    snap(h,&dir,"dirty-confirm",cx)?;
                    super::live_route_probe::press(h,"theme-switch-cancel",false,cx).await?;
                    anyhow::ensure!(rt.app().settings().snapshot().active_theme==original && h.update(cx,|v,_,_|v.shared.lock().unwrap().appearance_workspace.dirty)?);
                }
                press_suffix(h,"-source-trigger",cx).await?;
                snap(h,&dir,"picker",cx)?;
                press_suffix(h,&format!("-src-b-{id}"),cx).await?;
                if slug=="aurora-reference"{super::live_route_probe::press(h,"theme-switch-discard",false,cx).await?;}
                let state=snap(h,&dir,"selected",cx)?;
                anyhow::ensure!(state["selection"]["id"]==id,"selection did not reach runtime: {}",state["selection"]);

                anyhow::ensure!(rt.app().settings().snapshot().active_theme==twilight_theme::ThemeSelection::Builtin{id:preset},"save did not persist: {:?}",rt.app().settings().snapshot().active_theme);
                super::live_route_probe::press(h,"tb-appearance",false,cx).await?;
            }
            settle_pointer(h,cx).await?;
            let home=snap(h,&dir,if restart{"restart"}else{"closed"},cx)?;
            anyhow::ensure!(home["selection"]["id"]==id&&home["saved"]["id"]==id&&home["homeCount"]==12&&home["addedFirst"]=="a12"&&home["current"]=="a1"&&home["tool"]=="None","wrong home: {} {} {} {} {}",home["selection"],home["saved"],home["homeCount"],home["current"],home["tool"]);
            if std::env::var_os("TWILIGHT_GPUI_HOME_SIGNAL").is_some(){home_signal::run(h,&dir,&rt,cx).await?;return Ok(());}
            if std::env::var_os("TWILIGHT_GPUI_HOME_LOCATOR").is_some(){home_locator::run(h,&dir,&slug,&rt,cx).await?;return Ok(());}
            if std::env::var_os("TWILIGHT_GPUI_HOME_QUEUE_CHECK").is_some(){home_queue::run(h,&dir,&rt,cx).await?;return Ok(());}
            if !restart {
                if slug=="paper-light"{
                    let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
                    for width in [800,1264] {
                        cx.background_executor().spawn(async move{super::settings_navigation_probe::size_hidden(hwnd,width,727)}).await?;frame(h,cx).await?;
                        let narrow=snap(h,&dir,if width==800{"narrow"}else{"wide-again"},cx)?;
                        anyhow::ensure!(narrow["hasBar"]==(width==800),"Sound Field host did not hand playback to the bar on resize");
                    }
                }
                super::live_route_probe::press(h,"tb-menu",false,cx).await?;
                settle_pointer(h,cx).await?;
                let opened=snap(h,&dir,"open",cx)?;anyhow::ensure!(opened["sidebarOpen"]==true);
                if slug=="aurora-reference" && std::env::var_os("TWILIGHT_GPUI_ARCHIVE_ACTIONS").is_some(){archive_controls::run(h,&dir,cx).await?;}
                let navigation=super::live_route_probe::sidebar(h,"albums",cx).await;
                let album=snap(h,&dir,"albums-action",cx)?;
                let mut receipt=json!({"navigation":navigation.as_ref().ok(),"navigationError":navigation.err().map(|e|e.to_string()),"albumRoute":album["active"]});
                let play=super::live_route_probe::press(h,"pb-cover",false,cx).await;
                receipt["coverAction"]=json!(h.update(cx,|v,_,_|v.shared.lock().unwrap().playing_page_open)?);
                receipt["coverError"]=json!(play.err().map(|e|e.to_string()));
                fs::write(dir.join("inputs.json"),serde_json::to_vec_pretty(&receipt)?)?;anyhow::ensure!(receipt["navigationError"].is_null()&&receipt["albumRoute"]=="albums"&&receipt["coverAction"]==true&&receipt["coverError"].is_null(),"unreachable control: {receipt}");
            }
            Ok::<_,anyhow::Error>(())
        }.await;*result.lock().unwrap()=Some(job);cx.update(|c|c.quit());}).detach();});
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no preset result"))?
}
