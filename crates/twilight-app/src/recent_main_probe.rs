//! Real production recent-history route, with the source locator's 405 rows and one registered library provider.
use super::lyrics_settings_probe::{click, frame, hidden};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::twilight_db::{self, library::TrackInput};
type H = WindowHandle<TwilightDesktopApp>;
#[path="recent_input_probe.rs"] mod input;
pub use input::{run as run_input,run_selection};

fn seed(db: &twilight_db::TwilightDb, dir: &Path) -> anyhow::Result<()> {
    use std::io::Write;
    let sample = dir.join("fixture.wav");
    let length = 180 * 48_000u32 * 2;
    let mut wav = fs::File::create(&sample)?;
    wav.write_all(b"RIFF")?;
    wav.write_all(&(length + 36).to_le_bytes())?;
    wav.write_all(b"WAVEfmt ")?;
    for n in [16u32] {
        wav.write_all(&n.to_le_bytes())?
    }
    for n in [1u16, 1] {
        wav.write_all(&n.to_le_bytes())?
    }
    for n in [48_000u32, 96_000] {
        wav.write_all(&n.to_le_bytes())?
    }
    for n in [2u16, 16] {
        wav.write_all(&n.to_le_bytes())?
    }
    wav.write_all(b"data")?;
    wav.write_all(&length.to_le_bytes())?;
    wav.set_len((length + 44) as u64)?;
    drop(wav);
    let mut tracks = Vec::new();
    let mut stats = Vec::new();
    for i in 0..405 {
        let local = i % 2 == 0;
        let source = if local { "local" } else { "fixture-provider" };
        let artist = if local {
            "Local artist"
        } else {
            "Platform artist"
        };
        let id = format!("recent-{i}");
        let title = format!("Recent track {i:03}");
        if local {
            let file = dir.join(format!("{i}.wav"));
            fs::hard_link(&sample, &file)?;
            tracks.push(TrackInput {
                id: id.clone(),
                title: title.clone(),
                artist: artist.into(),
                album: "Recent album".into(),
                source: "local".into(),
                file_path: file.to_string_lossy().into_owned(),
                duration: 180.,
                codec: "WAV".into(),
                is_lossless: true,
                bits_per_sample: Some(16),
                sample_rate: Some(48000),
                ..Default::default()
            });
        }
        stats.push((id.clone(),json!({"id":id,"source":source,"title":title,"artist":artist,"album":"Recent album","duration":180,"format":if local{"WAV"}else{"FLAC"}})));
    }
    twilight_db::library::upsert_tracks(db, &tracks)?;
    db.write(|tx|{for(i,(id,row)) in stats.iter().enumerate(){tx.execute("INSERT INTO listening_track_stats(stat_key,track_snapshot_json,last_played_at,updated_at) VALUES(?1,?2,?3,1)",(id,row.to_string(),800-i as i64))?;}Ok(())})?;
    Ok(())
}
fn checked_bridge(rt: &TwilightRuntime) -> anyhow::Result<Value> {
    let n = rt.app().playback().native().unwrap();
    let c = n.router.committed_config();
    let x = n.engine.playback_info()?;
    anyhow::ensure!(
        c.output.as_str() == "bridge-pcm"
            && c.device_id == "48000/2"
            && x.output_info.actual_backend == "bridge-pcm",
        "refusing output {:?} / {}",
        c,
        x.output_info.actual_backend
    );
    Ok(
        json!({"committed":c.output,"device":c.device_id,"actual":x.output_info.actual_backend,"codec":x.codec,"source":x.source,"position":x.position}),
    )
}
fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    Ok(h.update(cx, |v, _, cx| v.provider_library.read(cx).observed())?)
}
async fn ready(h: H, total: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..55 {
        frame(h, cx).await?;
        let s = state(h, cx)?;
        if s["busy"] == false {
            anyhow::ensure!(s["error"] == "", "{s}");
            if s["filtered"] == total {
                return Ok(());
            }
        }
    }
    anyhow::bail!("recent expected {total}: {}", state(h, cx)?)
}
fn snap(h: H, dir: &Path, label: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let s = state(h, cx)?;
    h.update(cx,|_,w,cx|{
 hidden(w)?;w.render_to_image()?.save(dir.join(format!("gpui-{label}.png")))?;
 let audit=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
 fs::write(dir.join(format!("native-{label}.json")),serde_json::to_vec_pretty(&json!({"route":"recent","providerLibrary":s,"trigger":audit.get("ncm-recent-source"),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"row":audit.get("stream-row-0"),"locate":audit.get("recent-locate")}))?)?;Ok::<_,anyhow::Error>(())})?
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let temp = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", temp.path());
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let plugins = temp.path().join("plugins");
    let p = plugins.join("com.example.history-fixture");
    fs::create_dir_all(&p)?;
    fs::write(p.join("plugin.json"),json!({"id":"com.example.history-fixture","name":"Recent source fixture","version":"1.0.0","description":"offline registry","author":"QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network","library:read"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string())?;
    fs::write(
        p.join("index.mjs"),
        "export async function activate(ctx){await ctx.twilight.providers.register({id:'fixture-provider',name:'测试平台',capabilities:['library'],fetchUserLibrary:async()=>({playlists:[]})});}",
    )?;
    let ex = tokio::runtime::Runtime::new()?;
    let rt = ex.block_on(async {
        let mut cfg =
            twilight_core::TwilightRuntimeConfig::isolated(temp.path().join("profile"), None);
        cfg.plugins_dir = Some(plugins);
        cfg.bundled_plugins_dir = Some(temp.path().join("absent"));
        cfg.auto_activate_bundled_providers = false;
        let rt = TwilightRuntime::new(cfg)?;
        rt.choose_metadata_setup(false).await?;
        rt.plugin_manager().discover_plugins().await?;
        rt.set_plugin_enabled("com.example.history-fixture", true)
            .await?;
        rt.plugin_manager()
            .ensure_plugin_active("com.example.history-fixture")
            .await?;
        anyhow::ensure!(
            rt.recent_source_options()
                .await
                .iter()
                .any(|p| p.0 == "fixture-provider")
        );
        Ok::<_, anyhow::Error>(rt)
    })?;
    seed(rt.app().db(), temp.path())?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.watch_library = false;
        s.theme=ThemeMode::Light;
        s.smtc_enabled = false;
        s.track_activation_mode=twilight_core::TrackActivationMode::DoubleClick;
        s.online_lyrics_fallback = false;
        s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
        s.audio_processing.direct_mode = false;
        s.software_volume = 0.;
    })?;
    let eng = Arc::new(twilight_core::tae::Engine::new()?);
    rt.app().attach_native_engine(eng.clone())?;
    let cfg = twilight_core::tae::OutputConfig {
        output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    eng.set_output_backend(&cfg.output)?;
    eng.set_output_device(&cfg.device_id)?;
    eng.set_output_config(&cfg)?;
    rt.app().playback().apply_output_config(cfg)?;
    rt.app().playback().tick(now_epoch_ms())?;
    checked_bridge(&rt)?;
    let initial=rt.app().playback().load_tracks(&[twilight_db::queue::QueueInsertItem{track_id:"recent-338".into(),snapshot_json:None}],0,twilight_core::PlaybackOrderMode::ListLoop,"recent-locator-fixture",false)?;
    let original_queue=initial.window.as_ref().unwrap().queue.id.clone();
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move|cx|{
 gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_quit_mode(gpui::QuitMode::Explicit);cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish(cx);
 cx.spawn(async move|cx|{let job=async{
 let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(900.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{
 let mut v=TwilightDesktopApp::new(None,w,cx);ActiveThemeState::update_global(cx,|t|t.set_mode(ThemeMode::Light,false));v.navigate_to_page("recent",cx);v.project_playback(&rt,&initial,cx);v}))})?;
 ready(h,405,cx).await?;snap(h,&out,"all",cx)?;
 for _ in 0..18 {if state(h,cx)?["recentAnchor"]==338{break}frame(h,cx).await?;}
 anyhow::ensure!(state(h,cx)?["recentAnchor"]==338,"full history locate failed: {}",state(h,cx)?);
 click(h,"recent-locate",cx)?;frame(h,cx).await?;
 let anchored=state(h,cx)?;anyhow::ensure!(anchored["scroll"]["first"].as_u64().unwrap_or(0)>200,"no scroll: {anchored}");
 let unchanged=rt.app().playback().snapshot().window.unwrap();anyhow::ensure!(unchanged.queue.id==original_queue&&unchanged.current.unwrap().track_id=="recent-338");
 snap(h,&out,"located",cx)?;
 h.update(cx,|v,_,cx|{v.navigate_to_page("home",cx);v.navigate_to_page("recent",cx);})?;ready(h,405,cx).await?;
 click(h,"ncm-recent-source",cx)?;frame(h,cx).await?;snap(h,&out,"sources",cx)?;
 click(h,"ncm-recent-fixture-provider",cx)?;ready(h,202,cx).await?;snap(h,&out,"provider",cx)?;
 click(h,"ncm-recent-filter",cx)?;frame(h,cx).await?;snap(h,&out,"filters",cx)?;
 click(h,"ncm-recent-dsd",cx)?;ready(h,0,cx).await?;click(h,"ncm-recent-reset",cx)?;ready(h,202,cx).await?;
 click(h,"stream-refresh",cx)?;ready(h,202,cx).await?;
 // The current library must still play when another historical provider has been uninstalled.
 rt.app().db().write(|tx|{tx.execute("INSERT INTO listening_track_stats(stat_key,track_snapshot_json,last_played_at,updated_at) VALUES('old-service',?1,1,1)",[json!({"id":"opaque-old","source":"previous-provider","title":"Stored after uninstall","duration":20,"filePath":"never used"}).to_string()])?;Ok(())})?;
 click(h,"ncm-recent-source",cx)?;frame(h,cx).await?;click(h,"ncm-recent-all",cx)?;ready(h,406,cx).await?;
 checked_bridge(&rt)?;click(h,"recent-index-0",cx)?;super::lyrics_settings_probe::key(h,"enter",cx)?;
 let deadline=Instant::now()+Duration::from_secs(15);let mixed=loop{frame(h,cx).await?;if let Some(w)=rt.app().playback().snapshot().window && w.queue.total==406{break w}anyhow::ensure!(Instant::now()<deadline,"all-source queue: {}",state(h,cx)?);};
 anyhow::ensure!(mixed.queue.source_kind=="library" && rt.app().playback().snapshot().play_mode==twilight_core::PlaybackOrderMode::ListLoop);
 let last=twilight_db::queue::read_queue_page(rt.app().db(),&mixed.queue.id,405,1)?;anyhow::ensure!(last.items[0].track_id=="opaque-old"&&!last.items[0].snapshot_json.as_deref().unwrap_or("").contains("never used"));
 checked_bridge(&rt)?;
 click(h,"ncm-recent-source",cx)?;frame(h,cx).await?;click(h,"ncm-recent-local",cx)?;ready(h,203,cx).await?;
 // A real earlier play can reorder listening history. Capture the actual row the user sees,
 // not the ordinal in the original seed before that play.
 let target=h.update(cx,|v,_,cx|v.provider_library.read(cx).displayed_history_track(2))?.ok_or_else(||anyhow::anyhow!("displayed third row missing"))?;
 checked_bridge(&rt)?;click(h,"recent-index-2",cx)?;super::lyrics_settings_probe::key(h,"enter",cx)?;
 let deadline=Instant::now()+Duration::from_secs(20);let win=loop{frame(h,cx).await?;if let Some(w)=rt.app().playback().snapshot().window && w.current.as_ref().is_some_and(|e|e.track_id==target)&&w.queue.id!=mixed.queue.id{break w}
 anyhow::ensure!(Instant::now()<deadline,"expected {target} at row 2; current queue: {:?}; page {}",rt.app().playback().snapshot().window.as_ref().map(|w|(&w.queue.id,w.queue.total,w.queue.index,w.current.as_ref().map(|e|e.track_id.as_str()))),state(h,cx)?);};
 anyhow::ensure!(win.queue.total==203&&win.queue.index==2);let tail=twilight_db::queue::read_queue_page(rt.app().db(),&win.queue.id,200,3)?;
 let ids=tail.items.iter().map(|e|e.track_id.as_str()).collect::<Vec<_>>();anyhow::ensure!(ids==["recent-400","recent-402","recent-404"]);
 rt.app().playback().tick(now_epoch_ms())?;let mut audio=checked_bridge(&rt)?;
 let mut frames=0u64;let deadline=Instant::now()+Duration::from_secs(3);
 while frames==0 && Instant::now()<deadline {let packet=eng.pull_bridge_audio(1024)?;if packet.info.pcm.playing!=0 && !packet.bytes.is_empty(){anyhow::ensure!(packet.info.pcm.sample_rate==48000&&packet.info.pcm.channels==2);frames+=u64::from(packet.info.pcm.frames);}else{frame(h,cx).await?;}}
 anyhow::ensure!(frames>0,"no PCM was decoded");audio["frames"]=frames.into();
 // The audio acknowledgment can precede the next projected UI frame. Wait for the actual
 // player-bar title, selected history row and view to catch up, without publishing a test snapshot.
 let title=twilight_db::library::get_track_by_id(rt.app().db(),&target)?.ok_or_else(||anyhow::anyhow!("selected recording disappeared"))?.title;
 let deadline=Instant::now()+Duration::from_secs(10);
 loop {frame(h,cx).await?;
     let (shown,row)=h.update(cx,|v,_,cx|(v.shell.read(cx).model.playback.title.clone(),
         v.provider_library.read(cx).displayed_playing_row().map(|(id,i)|(id.to_owned(),i))))?;
     if shown==title && row.as_ref().is_some_and(|(id,_)|id==&target) {
         audio["displayRow"]=row.unwrap().1.into();break;
     }
     anyhow::ensure!(Instant::now()<deadline,"waiting for {target} / {title}; bar={shown}, highlighted={row:?}, view={}",state(h,cx)?);}
 audio["displayTitle"]=title.into();snap(h,&out,"local-play",cx)?;
 rt.app().playback().pause()?;
 // Inject one broken historical snapshot in the disposable database. The UI must offer retry,
 // not turn an unsuccessful read into a legitimate zero-song history.
 rt.app().db().write(|tx|{tx.execute("INSERT INTO listening_track_stats(stat_key,track_snapshot_json,last_played_at,updated_at) VALUES('fixture-read-error','{',1,1)",[])?;Ok(())})?;
 click(h,"stream-refresh",cx)?;
 for _ in 0..30 {frame(h,cx).await?;let s=state(h,cx)?;if s["busy"]==false && s["error"].as_str().is_some_and(|e|!e.is_empty()){break}}
 anyhow::ensure!(state(h,cx)?["error"].as_str().is_some_and(|e|!e.is_empty()),"bad read was reported as empty");snap(h,&out,"error",cx)?;
 rt.app().db().write(|tx|{tx.execute("DELETE FROM listening_track_stats WHERE stat_key='fixture-read-error'",[])?;Ok(())})?;
 click(h,"recent-retry",cx)?;ready(h,203,cx).await?;
 rt.app().db().write(|tx|{tx.execute("DELETE FROM listening_track_stats",[])?;Ok(())})?;
 ready(h,0,cx).await?;snap(h,&out,"empty",cx)?;
 rt.app().db().write(|tx|{tx.execute("INSERT INTO listening_track_stats(stat_key,track_snapshot_json,last_played_at,updated_at) VALUES('fixture-return',?1,1,1)",[json!({"id":"recent-4","source":"local","title":"Recent track 004"}).to_string()])?;Ok(())})?;
 ready(h,1,cx).await?;
 fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"sourceFixture":405,"recoveredReadError":true,"liveCounts":[203,0,1],"allIncludingUnavailable":406,"retainedMode":"listLoop","locatedWithoutQueueMutation":338,"restoredAfterDsdReset":202,"native":{"all":405,"registeredSource":202,"local":203,"position":win.queue.index,"selected":target,"pageOffset":200,"lastRows":ids},"audio":audio,"hidden":true}))?)?;
 h.update(cx,|_,w,_|w.remove_window())?;Ok::<_,anyhow::Error>(())}.await;*done.lock().unwrap()=Some(job);cx.update(|cx|cx.quit());}).detach();});
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("history probe incomplete"))?
}
