use super::lyrics_settings_probe::{click, frame, hidden};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
type H = WindowHandle<TwilightDesktopApp>;
fn seed(profile: &Path) -> anyhow::Result<()> {
    let dir = profile.join("fixture-source");
    fs::create_dir_all(&dir)?;
    for n in ["local", "red", "blue"] {
        wav(&profile.join(format!("{n}.wav")))?;
    }
    fs::write(dir.join("plugin.json"),json!({"id":"com.example.catalog-test","name":"Fixture","version":"1.0.0","description":"Test","author":"Test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}).to_string())?;
    let paths = json!([profile.join("red.wav"), profile.join("blue.wav")]);
    fs::write(dir.join("index.js"),r#"module.exports={async activate(ctx){for(const [i,id] of ['red','blue','down'].entries())await ctx.twilight.mediaProviders.register({id,name:['红录音室','蓝录音室','离线音源'][i],capabilities:['search','playbackUrl'],async searchSongs(q){if(q==='slow')await new Promise(r=>setTimeout(r,1100));if(id==='down'||q==='offline')throw Error('fixture offline');return {total:1,items:[{id:'shared',title:q+' '+id,artist:'Chamber Trio',album:'Five Signals',duration:12,format:'wav',source:id}]};},async getPlaybackUrl(){return {url:__FILES__[i]}}});}}"#.replace("__FILES__",&paths.to_string()))?;
    Ok(())
}
fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx,|v,_,cx|{
    let p=v.local_pages.read(cx);let s=p.online_catalog.as_ref();let rows=p.library_rows.as_ref().map(|r|(r.read)(0..r.total)).transpose().map_err(|e|anyhow::anyhow!("{e:?}"))?.unwrap_or_default();
    Ok::<_,anyhow::Error>(json!({"query":p.model.search_query,"toggle":p.model.online_search_enabled,"summary":s.map(|s|&s.summary),"health":s.map(|s|&s.health),"rows":rows.iter().map(|(_,r)|json!({"key":r.id,"title":r.title,"source":s.and_then(|s|s.labels.get(&r.id))})).collect::<Vec<_>>()}))
})?
}
async fn idle(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    for _ in 0..70 {
        frame(h, cx).await?;
        let s = state(h, cx)?;
        if s["summary"]
            .as_str()
            .is_some_and(|v| !v.starts_with("正在"))
        {
            return Ok(s);
        }
    }
    Err(anyhow::anyhow!("search unfinished: {}", state(h, cx)?))
}
fn snap(h: H, out: &Path, n: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let s = state(h, cx)?;
    fs::write(
        out.join(format!("native-{n}.json")),
        serde_json::to_vec_pretty(&s)?,
    )?;
    h.update(cx, |_, w, _| {
        hidden(w)?;
        w.render_to_image()?
            .save(out.join(format!("gpui-{n}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn query(h: H, q: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    super::genre_workspace_probe::text(h, "catalog-search-input", q, cx).await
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
        .prefix("native-online-")
        .tempdir_in(&out)?
        .keep();
    seed(&profile)?;
    let folder = profile.clone();
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let end = result.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());cx.set_quit_mode(gpui::QuitMode::Explicit);
 cx.spawn(async move|cx|{let run=async{let mut cfg=twilight_core::TwilightRuntimeConfig::isolated(profile.join("user"),None);cfg.plugins_dir=Some(profile.join("plugins"));cfg.bundled_plugins_dir=Some(profile.join("no-bundles"));cfg.auto_activate_bundled_providers=false;let rt=TwilightRuntime::new(cfg)?;rt.choose_metadata_setup(false).await?;upsert_tracks(rt.app().db(),&[TrackInput{id:"shared".into(),file_path:profile.join("local.wav").to_string_lossy().into(),source:"local".into(),title:"Signal local".into(),artist:"Chamber Trio".into(),album:"Five Signals".into(),duration:12.,..Default::default()}])?;rt.app().update_settings(|s|{s.onboarding_completed=true;s.watch_library=false;s.audio_output=twilight_core::tae::OutputBackend::from_wire("bridge-pcm");s.audio_device="48000/2".into();s.audio_processing.direct_mode=false;s.software_volume=0.;s.smtc_enabled=false;s.online_lyrics_fallback=false;s.library_folders=vec![folder.to_string_lossy().into(),folder.join("100%_Live/Set").to_string_lossy().into()];})?;
 let engine=Arc::new(twilight_core::tae::Engine::new()?);rt.app().attach_native_engine(engine.clone())?;
 let bridge=twilight_core::tae::OutputConfig{output:twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),device_id:"48000/2".into(),..Default::default()};
 engine.set_output_backend(&bridge.output)?;engine.set_output_device(&bridge.device_id)?;engine.set_output_config(&bridge)?;let committed=rt.app().playback().apply_output_config(bridge)?;anyhow::ensure!(committed.committed_config.output.as_str()=="bridge-pcm"&&committed.committed_config.device_id=="48000/2","输出路由未确认内存桥");
 let route_check=||->anyhow::Result<Value>{let wall=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;rt.app().playback().tick(wall)?;let c=rt.app().playback().native().unwrap().router.committed_config();let i=engine.playback_info()?;anyhow::ensure!(c.output.as_str()=="bridge-pcm"&&c.device_id=="48000/2"&&i.output_info.actual_backend=="bridge-pcm","不再继续：路由 {} / {}，实际 {}",c.output.as_str(),c.device_id,i.output_info.actual_backend);Ok(json!({"committed":c,"actual":i.output_info.actual_backend,"source":i.source,"codec":i.codec,"decodedChannels":i.decoded_channels,"decodedSampleRate":i.decoded_sample_rate}))};
 let _=route_check()?;
 let stack=rt.app().playback().native().unwrap();let mut dsp=stack.dsp.processing();if dsp.direct_mode{dsp.direct_mode=false;stack.dsp.apply_classic_processing(dsp,true)?;}engine.set_volume(0.)?;let before=engine.playback_info()?;fs::write(out.join("bridge-preflight.json"),serde_json::to_vec_pretty(&json!({"committed":committed.committed_config,"reported":before.output_backend,"actual":before.output_info.actual_backend,"directMode":stack.dsp.processing().direct_mode}))?)?;
 anyhow::ensure!(before.output_info.actual_backend=="bridge-pcm"&&!stack.dsp.processing().direct_mode,"拒绝播放：输出未切换至内存桥");let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(900.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);v.runtime=Some(rt.clone());v.navigate_to_page("allSongs",cx);v}))})?;


 frame(h,cx).await?;query(h,"Signal",cx).await?;click(h,"sl-online-search-toggle",cx)?;let s=idle(h,cx).await?;anyhow::ensure!(s["rows"].as_array().unwrap().len()==1,"{s}");snap(h,&out,"no-provider",cx)?;
 let src=profile.join("fixture-source");let receipt=out.join("plugin-approval.json");let service=rt.clone();cx.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{service.initialize_async().await?;let preview=service.preview_dev_dir_install(&src).await?;anyhow::ensure!(preview.plugin_id=="com.example.catalog-test"&&preview.permissions==["network"]&&!preview.built_in_blocked,"unexpected fixture permission declaration");fs::write(receipt,serde_json::to_vec_pretty(&preview)?)?;service.install_dev_directory_confirmed(&src,true).await?;Ok::<_,anyhow::Error>(())})).await??;
 query(h,"slow",cx).await?;frame(h,cx).await?;cx.background_executor().timer(Duration::from_millis(420)).await;query(h,"Signal",cx).await?;let s=idle(h,cx).await?;cx.background_executor().timer(Duration::from_millis(1200)).await;frame(h,cx).await?;
 anyhow::ensure!(s["rows"].as_array().unwrap().len()==3 && s["summary"].as_str().unwrap_or("").contains("不可用") && state(h,cx)?==s,"{s}");snap(h,&out,"partial",cx)?;
 let rows=s["rows"].as_array().unwrap();let index=rows.iter().position(|r|r["title"]=="Signal blue").unwrap();route_check()?;click(h,&format!("sl-row-{index}"),cx)?;
 for _ in 0..30{frame(h,cx).await?;if engine.playback_info()?.source.ends_with("blue.wav"){break}}
 let info=engine.playback_info()?;anyhow::ensure!(info.source.ends_with("blue.wav") && info.output_info.actual_backend=="bridge-pcm","{}",info.source);
 let queue=rt.app().db().read(|c|{let mut s=c.prepare("SELECT coalesce(json_extract(s.payload_json,'$.source'),'local') FROM queue_entries e JOIN queues q ON q.id=e.queue_id LEFT JOIN queue_snapshots s ON s.queue_id=e.queue_id AND s.entry_id=e.entry_id WHERE q.source_kind='search' ORDER BY e.original_position")?;Ok(s.query_map([],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?)})?;anyhow::ensure!(queue==["blue","local","red"],"{queue:?}");
 fs::write(out.join("playback.json"),serde_json::to_vec_pretty(&json!({"clicked":rows[index],"actual":route_check()?,"queue":queue}))?)?;snap(h,&out,"playing",cx)?;query(h,"offline",cx).await?;let failed=idle(h,cx).await?;anyhow::ensure!(failed["rows"].as_array().unwrap().is_empty()&&failed["summary"].as_str().unwrap_or("").contains("3/3"),"{failed}");snap(h,&out,"failed",cx)?;
 query(h,"slow",cx).await?;frame(h,cx).await?;click(h,"sl-online-search-toggle",cx)?;cx.background_executor().timer(Duration::from_millis(1600)).await;frame(h,cx).await?;let off=state(h,cx)?;anyhow::ensure!(off["toggle"]==false&&off["summary"].is_null(),"{off}");snap(h,&out,"off",cx)?;
 h.update(cx,|_,w,_|w.remove_window())?;Ok::<_,anyhow::Error>(())}.await;*end.lock().unwrap()=Some(run);cx.update(|cx|cx.quit());}).detach();});
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("online probe incomplete"))?
}
