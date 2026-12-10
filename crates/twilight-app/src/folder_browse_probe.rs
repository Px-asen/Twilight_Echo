use super::lyrics_settings_probe::{click, frame, hidden};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
type H = WindowHandle<TwilightDesktopApp>;
fn snap(h: H, out: &Path, n: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{
        hidden(w)?;w.render_to_image()?.save(out.join(format!("gpui-{n}.png")))?;
        let lp=v.local_pages.read(cx);
        let tracks=if lp.model.curation.active_folder.is_some(){lp.library_rows.as_ref().map(|r|(r.read)(0..r.total)).transpose().map_err(|e|anyhow::anyhow!("{e:?}"))?.unwrap_or_default()}else{vec![]};
        fs::write(out.join(format!("native-{n}.json")),serde_json::to_vec_pretty(&json!({"folder":lp.model.curation.active_folder,"cards":lp.model.curation.folders,"rows":tracks,"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
fn seed(db: &twilight_core::twilight_db::TwilightDb, folder: &Path) -> anyhow::Result<()> {
    let mut inputs = vec![];
    for (id, sub, title) in [
        ("a", "100%_Live/Set", "Glass Sonata"),
        ("b", "100%_Live", "Arrival"),
        ("c", "100XXLive", "Interlude"),
        ("d", "100%_Live/Set", "Finale"),
    ] {
        let dir = folder.join(sub);
        fs::create_dir_all(&dir)?;
        let file = dir.join(format!("{id}.wav"));
        wav(&file)?;
        inputs.push(TrackInput {
            id: id.into(),
            file_path: file.to_string_lossy().into(),
            source: "local".into(),
            artist: "Atlas Quartet".into(),
            album: "Night Sessions".into(),
            title: title.into(),
            duration: 12.,
            sample_rate: Some(48000),
            bits_per_sample: Some(16),
            codec: "WAV".into(),
            ..Default::default()
        });
    }
    upsert_tracks(db, &inputs)?;
    Ok(())
}
fn wav(path: &Path) -> anyhow::Result<()> {
    const DATA: u32 = 48000 * 2 * 2 * 12;
    let mut b = Vec::from(&b"RIFF"[..]);
    b.extend((DATA + 36).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(48000u32.to_le_bytes());
    b.extend(192000u32.to_le_bytes());
    b.extend(4u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(DATA.to_le_bytes());
    b.resize((DATA + 44) as usize, 0);
    fs::write(path, b)?;
    Ok(())
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("native-folders-")
        .tempdir_in(&out)?
        .keep();
    let folder = profile.join("Collection");
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let end = result.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());cx.set_quit_mode(gpui::QuitMode::Explicit);
 cx.spawn(async move|cx|{let run=async{let rt=TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(profile.clone(),None))?;rt.choose_metadata_setup(false).await?;seed(rt.app().db(),&folder)?;rt.app().update_settings(|s|{s.onboarding_completed=true;s.watch_library=false;s.audio_output=twilight_core::tae::OutputBackend::from_wire("bridge-pcm");s.audio_device="48000/2".into();s.audio_processing.direct_mode=false;s.software_volume=0.;s.smtc_enabled=false;s.online_lyrics_fallback=false;s.library_folders=vec![folder.to_string_lossy().into(),folder.join("100%_Live/Set").to_string_lossy().into()];})?;
 let engine=Arc::new(twilight_core::tae::Engine::new()?);rt.app().attach_native_engine(engine.clone())?;
 let bridge=twilight_core::tae::OutputConfig{output:twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),device_id:"48000/2".into(),..Default::default()};
 engine.set_output_backend(&bridge.output)?;engine.set_output_device(&bridge.device_id)?;engine.set_output_config(&bridge)?;let committed=rt.app().playback().apply_output_config(bridge)?;anyhow::ensure!(committed.committed_config.output.as_str()=="bridge-pcm"&&committed.committed_config.device_id=="48000/2","输出路由未确认内存桥");
 let route_check=||->anyhow::Result<Value>{let wall=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;rt.app().playback().tick(wall)?;let c=rt.app().playback().native().unwrap().router.committed_config();let i=engine.playback_info()?;anyhow::ensure!(c.output.as_str()=="bridge-pcm"&&c.device_id=="48000/2"&&i.output_info.actual_backend=="bridge-pcm","不再继续：路由 {} / {}，实际 {}",c.output.as_str(),c.device_id,i.output_info.actual_backend);Ok(json!({"committed":c,"actual":i.output_info.actual_backend,"source":i.source,"codec":i.codec,"decodedChannels":i.decoded_channels,"decodedSampleRate":i.decoded_sample_rate}))};
 let _=route_check()?;
 let stack=rt.app().playback().native().unwrap();let mut dsp=stack.dsp.processing();if dsp.direct_mode{dsp.direct_mode=false;stack.dsp.apply_classic_processing(dsp,true)?;}engine.set_volume(0.)?;let before=engine.playback_info()?;fs::write(out.join("bridge-preflight.json"),serde_json::to_vec_pretty(&json!({"committed":committed.committed_config,"reported":before.output_backend,"actual":before.output_info.actual_backend,"directMode":stack.dsp.processing().direct_mode}))?)?;
 anyhow::ensure!(before.output_info.actual_backend=="bridge-pcm"&&!stack.dsp.processing().direct_mode,"拒绝播放：输出未切换至内存桥");let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(900.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);v.runtime=Some(rt.clone());v.navigate_to_page("folders",cx);v}))})?;

 frame(h,cx).await?;snap(h,&out,"grid",cx)?;
 click(h,"sl-open-folder:100%_Live",cx)?;frame(h,cx).await?;snap(h,&out,"detail",cx)?;
 let rows=h.update(cx,|v,_,cx|{let p=v.local_pages.read(cx);let r=p.library_rows.as_ref().unwrap();(r.read)(0..r.total)})?.map_err(|e|anyhow::anyhow!("{e:?}"))?;
 anyhow::ensure!(rows.iter().map(|(_,r)|r.id.as_str()).collect::<Vec<_>>()==["b","d","a"],"wrong ordered folder members: {rows:?}");
 route_check()?;click(h,"sl-play-all",cx)?;for _ in 0..15 {frame(h,cx).await?;if engine.playback_info()?.source.ends_with("b.wav"){break;}}
 let info=engine.playback_info()?;anyhow::ensure!(info.source.ends_with("b.wav")&&info.output_info.actual_backend=="bridge-pcm","{:?}",info.source);
 let persisted=rt.app().db().read(|c|{let mut stmt=c.prepare("SELECT track_id FROM queue_entries WHERE queue_id=(SELECT id FROM queues WHERE source_kind='library' ORDER BY rowid DESC LIMIT 1) ORDER BY position")?;Ok(stmt.query_map([],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?)})?;anyhow::ensure!(persisted==["b","d","a"],"SQLite queue: {persisted:?}");
 fs::write(out.join("playback.json"),serde_json::to_vec_pretty(&json!({"engine":route_check()?,"opened":info.source,"persistedQueue":persisted,"orderedMembers":rows.iter().map(|(_,r)|&r.id).collect::<Vec<_>>()}))?)?;
 click(h,"sl-folder-back",cx)?;frame(h,cx).await?;snap(h,&out,"back",cx)?;
 h.update(cx,|v,_,cx|v.handle_local_action(twilight_pages::local_pages::LocalPagesAction::SetSearchQuery("Glass".into()),cx))?;
 frame(h,cx).await?;snap(h,&out,"search",cx)?;anyhow::ensure!(h.update(cx,|v,_,cx|v.local_pages.read(cx).model.curation.folders.len())?==3);
 h.update(cx,|_,w,_|w.remove_window())?;Ok::<_,anyhow::Error>(())}.await;*end.lock().unwrap()=Some(run);cx.update(|cx|cx.quit());}).detach();});
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("folder probe incomplete"))?
}
