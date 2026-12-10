//! Production GPUI window and durable queue, isolated SQLite, native in-memory Bridge PCM only, no speaker or provider network.
use super::genre_workspace_probe::{bring, text};
use super::lyrics_settings_probe::{click, frame, hidden};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::twilight_db::{self, library::TrackInput};
type H = WindowHandle<TwilightDesktopApp>;
fn wav(path: &Path) -> anyhow::Result<()> {
    const DATA:u32=48000*2*2*180;let mut b = Vec::from(&b"RIFF"[..]);
    b.extend((DATA+36).to_le_bytes());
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
    b.resize((DATA+44) as usize, 0);
    fs::write(path, b)?;
    Ok(())
}
fn seed(db: &twilight_db::TwilightDb, root: &Path) -> anyhow::Result<()> {
    let doc: Value = serde_json::from_str(include_str!(
        "../../../scripts/fixtures/genre-browse-data.json"
    ))?;
    fs::create_dir_all(root)?;
    wav(&root.join("source-good.wav"))?;
    let get = |v: &Value, k: &str| v[k].as_str().unwrap().to_owned();
    let mut rows = vec![];
    let mut inputs = vec![];
    let mut keys = vec![];
    for e in doc["sources"].as_array().unwrap() {
        let entity = doc["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == e["entity"])
            .unwrap();
        let id = get(e, "id");
        let provider = get(e, "provider");
        let tid = get(e, "track");
        let mut v = json!({"id":tid,"source":provider,"title":entity["title"],"artist":entity["artist"],"album":"Cassette Atlas","albumId":"cassette","format":e["format"],"bitDepth":e["depth"],"sampleRate":48000,"releaseDate":e["year"].to_string(),"genre":e["genre"],"duration":180});
        if provider == "local" {
            let f = root.join(format!("{id}.wav"));
            v["filePath"] = f.to_string_lossy().to_string().into();
            inputs.push(TrackInput {
                id: tid.clone(),
                file_path: f.to_string_lossy().into(),
                source: provider.clone(),
                title: get(entity, "title"),
                artist: get(entity, "artist"),
                album: "Cassette Atlas".into(),
                genre: get(e, "genre"),
                duration: 180.0,
                codec: "WAV".into(),
                bits_per_sample: e["depth"].as_i64(),
                sample_rate: Some(48000),
                source_payload_json: Some(v.to_string()),
                ..Default::default()
            });
        }
        let key = twilight_db::playlist_migration::source_key(&v)?;
        if provider == "local" {
            keys.push((id.clone(), key.clone()))
        }
        rows.push((e.clone(), v, key));
    }
    twilight_db::library::upsert_tracks(db, &inputs)?;
    db.write(|tx| {
        for e in doc["entities"].as_array().unwrap() {
            tx.execute(
                "INSERT INTO catalog_entities VALUES(?,?,?,?,?)",
                (
                    get(e, "id"),
                    get(e, "kind"),
                    get(e, "title"),
                    get(e, "artist"),
                    get(e, "identity"),
                ),
            )?;
        }
        for (e, v, key) in &rows {
            let id = get(e, "id");
            let prov = get(e, "provider");
            tx.execute(
                "INSERT INTO catalog_sources VALUES(?,?,?,?,?,'cassette',?,?,?)",
                (
                    &id,
                    key,
                    &prov,
                    get(e, "track"),
                    get(e, "entity"),
                    format!("{prov}:cassette"),
                    v.to_string(),
                    get(e, "availability"),
                ),
            )?;
            tx.execute("INSERT INTO catalog_memberships VALUES('library',?)", [&id])?;
            tx.execute(
                "DELETE FROM catalog_pending WHERE track_id=?",
                [get(e, "track")],
            )?;
        }
        Ok(())
    })?;
    let good = keys
        .iter()
        .find(|x| x.0 == "source-good")
        .unwrap()
        .1
        .clone();
    let missing = keys.iter().find(|x| x.0 == "source-old").unwrap().1.clone();
    twilight_db::personal::upsert_app_kv_domain(db,"core:versions",1,&json!({"tracks:versions:cut":{"id":"cut","label":"明确等价版本","sources":[good,missing],"preferredSource":missing}}).to_string())?;
    Ok(())
}
fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx, |v, _, cx| {
        v.local_pages
            .read(cx)
            .genre_browser
            .as_ref()
            .map(|p| {
                let p = p.read(cx);
                if !p.vm_error.is_empty() {
                    return Err(anyhow::anyhow!("{}", p.vm_error));
                }
                Ok(p.frame.clone())
            })
            .unwrap_or_else(|| Err(anyhow::anyhow!("browser missing")))
    })?
}
async fn idle(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    for _ in 0..80 {
        frame(h, cx).await?;
        let v = state(h, cx)?;
        if v["busy"] == false && v["state"]["playingId"].is_null() {
            if v["state"]["blocked"] != true {
                anyhow::ensure!(
                    v["state"]["error"].as_str().unwrap_or("").is_empty(),
                    "{}",
                    v["state"]["error"]
                )
            }
            return Ok(v);
        }
    }
    anyhow::bail!("browser timed out")
}
async fn press(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    bring(h, id, cx).await?;
    click(h, id, cx)?;
    idle(h, cx).await
}
fn snap(h: H, out: &Path, n: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{hidden(w)?;w.render_to_image()?.save(out.join(format!("gpui-{n}.png")))?;let p=v.local_pages.read(cx).genre_browser.as_ref().unwrap().read(cx);fs::write(out.join(format!("native-{n}.json")),serde_json::to_vec_pretty(&json!({"hidden":true,"frame":p.frame,"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
fn row(s: &Value, page: &str, key: &str, id: &str) -> anyhow::Result<usize> {
    s["state"][page]["items"]
        .as_array()
        .and_then(|a| a.iter().position(|n| n[key] == id))
        .ok_or_else(|| anyhow::anyhow!("no {id} in {page}: {}", s["state"][page]))
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("native-genre-")
        .tempdir_in(&out)?
        .keep();
    let folder = profile.join("authorized-audio");
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let end = result.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());cx.set_quit_mode(gpui::QuitMode::Explicit);
 cx.spawn(async move|cx|{let run=async{let rt=TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(profile.clone(),None))?;rt.choose_metadata_setup(false).await?;seed(rt.app().db(),&folder)?;rt.app().update_settings(|s|{s.onboarding_completed=true;s.watch_library=false;s.audio_output=twilight_core::tae::OutputBackend::from_wire("bridge-pcm");s.audio_device="48000/2".into();s.audio_processing.direct_mode=false;s.software_volume=0.;s.smtc_enabled=false;s.online_lyrics_fallback=false;s.library_folders=vec![folder.to_string_lossy().into()];})?;
 let engine=Arc::new(twilight_core::tae::Engine::new()?);rt.app().attach_native_engine(engine.clone())?;
 let bridge=twilight_core::tae::OutputConfig{output:twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),device_id:"48000/2".into(),..Default::default()};
 engine.set_output_backend(&bridge.output)?;engine.set_output_device(&bridge.device_id)?;engine.set_output_config(&bridge)?;let committed=rt.app().playback().apply_output_config(bridge)?;anyhow::ensure!(committed.committed_config.output.as_str()=="bridge-pcm"&&committed.committed_config.device_id=="48000/2","输出路由未确认内存桥");
 let route_check=||->anyhow::Result<Value>{let wall=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;rt.app().playback().tick(wall)?;let c=rt.app().playback().native().unwrap().router.committed_config();let i=engine.playback_info()?;anyhow::ensure!(c.output.as_str()=="bridge-pcm"&&c.device_id=="48000/2"&&i.output_info.actual_backend=="bridge-pcm","不再继续：路由 {} / {}，实际 {}",c.output.as_str(),c.device_id,i.output_info.actual_backend);Ok(json!({"committed":c,"actual":i.output_info.actual_backend,"source":i.source,"codec":i.codec,"decodedChannels":i.decoded_channels,"decodedSampleRate":i.decoded_sample_rate}))};
 let _=route_check()?;
 let stack=rt.app().playback().native().unwrap();let mut dsp=stack.dsp.processing();if dsp.direct_mode{dsp.direct_mode=false;stack.dsp.apply_classic_processing(dsp,true)?;}engine.set_volume(0.)?;let before=engine.playback_info()?;fs::write(out.join("bridge-preflight.json"),serde_json::to_vec_pretty(&json!({"committed":committed.committed_config,"reported":before.output_backend,"actual":before.output_info.actual_backend,"directMode":stack.dsp.processing().direct_mode}))?)?;
 anyhow::ensure!(before.output_info.actual_backend=="bridge-pcm"&&!stack.dsp.processing().direct_mode,"拒绝播放：输出未切换至内存桥");let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(900.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);v.runtime=Some(rt.clone());v.navigate_to_page("genres",cx);v}))})?;
 frame(h,cx).await?;click(h,"genre-workspace-hierarchy",cx)?;let page=idle(h,cx).await?;anyhow::ensure!(page["state"]["page"]["total"]==24,"{}",page);snap(h,&out,"browse",cx)?;
 let s=press(h,"gb-page-next",cx).await?;anyhow::ensure!(s["state"]["page"]["offset"]==20);press(h,"gb-page-prev",cx).await?;
 text(h,"gb-results-input","Night Drive",cx).await?;let s=press(h,"gb-results-input-submit",cx).await?;anyhow::ensure!(s["state"]["page"]["total"]==2);snap(h,&out,"namesakes",cx)?;
 press(h,"gb-dimension-trigger",cx).await?;let s=press(h,"gb-dimension-opt-1",cx).await?;anyhow::ensure!(s["state"]["facets"]["available"]==false);snap(h,&out,"unknown",cx)?;
 press(h,"gb-dimension-trigger",cx).await?;let s=press(h,"gb-dimension-opt-7",cx).await?;let i=row(&s,"facets","value","WAV")?;press(h,&format!("gb-facet-{i}"),cx).await?;let s=press(h,"gb-apply",cx).await?;anyhow::ensure!(s["state"]["page"]["total"]==1);snap(h,&out,"facet",cx)?;press(h,"gb-remove-filter-0",cx).await?;press(h,"gb-dimension-trigger",cx).await?;let s=press(h,"gb-dimension-opt-0",cx).await?;
 let i=row(&s,"page","id","night")?;let s=press(h,&format!("gb-item-{i}"),cx).await?;anyhow::ensure!(s["state"]["members"]["total"]==24);let s=press(h,"gb-members-next",cx).await?;anyhow::ensure!(s["state"]["members"]["offset"]==20);
 let a=row(&s,"members","sourceId","source-ncm")?;
 bring(h,&format!("gb-evidence-{a}"),cx).await?;snap(h,&out,"members",cx)?;
 let s=press(h,&format!("gb-evidence-{a}"),cx).await?;anyhow::ensure!(s["state"]["evidence"]["selection"]["genreIds"]==json!(["genre:jazz"]));bring(h,"gb-save-override",cx).await?;snap(h,&out,"evidence",cx)?;
 let s=press(h,"gb-clear-override",cx).await?;anyhow::ensure!(s["state"]["evidence"]["selection"]["override"]==json!([]));bring(h,"gb-save-override",cx).await?;snap(h,&out,"empty",cx)?;
 let mut s=s;if row(&s,"members","sourceId","source-ncm").is_err(){s=press(h,"gb-members-next",cx).await?;}let a=row(&s,"members","sourceId","source-ncm")?;press(h,&format!("gb-evidence-{a}"),cx).await?;let mut s=press(h,"gb-reset-override",cx).await?;anyhow::ensure!(s["state"]["evidence"]["selection"]["override"].is_null(),"未还原自动：{}",s["state"]["evidence"]);if row(&s,"members","sourceId","source-qq").is_err(){s=press(h,"gb-members-next",cx).await?;}let b=row(&s,"members","sourceId","source-qq")?;let good=row(&s,"members","sourceId","source-good")?;let missing=row(&s,"members","sourceId","source-old")?;
 let s=press(h,&format!("gb-collection-{b}"),cx).await?;anyhow::ensure!(s["state"]["evidenceTarget"]["id"]=="qq:cassette");bring(h,"gb-save-override",cx).await?;snap(h,&out,"collection",cx)?;
 route_check()?;let s=press(h,&format!("gb-play-{good}"),cx).await?;fs::write(out.join("bridge-direct.json"),serde_json::to_vec_pretty(&route_check()?)?)?;snap(h,&out,"direct",cx)?;anyhow::ensure!(s["state"]["playError"].as_str().is_none_or(str::is_empty),"直接播放失败：{} / {}",s["state"]["playError"],s["state"]["members"]["items"]);let db=rt.app().db().clone();
 let last=||db.read(|c|Ok(c.query_row("SELECT source_meta_json FROM queues WHERE source_kind='genre-source' ORDER BY rowid DESC LIMIT 1",[],|r|r.get::<_,String>(0))?)).map_err(anyhow::Error::from).and_then(|s|Ok(serde_json::from_str::<Value>(&s)?));
 anyhow::ensure!(last()?["sourceId"]=="source-good","{}",state(h,cx)?["state"]["playError"]);
 route_check()?;let s=press(h,&format!("gb-unified-{missing}"),cx).await?;fs::write(out.join("bridge-unified.json"),serde_json::to_vec_pretty(&route_check()?)?)?;anyhow::ensure!(s["state"]["unifiedResult"]["sourceId"]=="source-good"&&s["state"]["unifiedResult"]["attempts"][0]["sourceId"]=="source-old","{}",s["state"]);snap(h,&out,"playback",cx)?;
 // Navigating away from an open drawer and returning retains the selected entity, offset and evidence.
 h.update(cx,|v,_,cx|v.navigate_to_page("recent",cx))?;frame(h,cx).await?;h.update(cx,|v,_,cx|v.navigate_to_page("genres",cx))?;let s=idle(h,cx).await?;anyhow::ensure!(s["state"]["selectedEntity"]["id"]=="night"&&s["state"]["members"]["offset"]==20&&s["state"]["evidenceTarget"]["id"]=="qq:cassette");snap(h,&out,"return",cx)?;
 twilight_db::genre_store::workspace_edit(&db,&json!({"action":"create","name":"新的流派","nameEn":"Another Genre","revision":s["state"]["token"]["genresRevision"]}))?;for _ in 0..15{frame(h,cx).await?;if state(h,cx)?["state"]["blocked"]==true{break}}anyhow::ensure!(state(h,cx)?["state"]["blocked"]==true);bring(h,"gb-refresh",cx).await?;snap(h,&out,"stale",cx)?;press(h,"gb-refresh",cx).await?;
 let selected=last()?;route_check()?;let info=engine.playback_info()?;fs::write(out.join("bridge-final.json"),serde_json::to_vec_pretty(&info)?)?;anyhow::ensure!(info.source.ends_with("source-good.wav")&&info.output_info.actual_backend=="bridge-pcm","{} / {}",info.source,info.output_backend);h.update(cx,|_,w,_|w.remove_window())?;fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"profile":profile,"audioEngine":info.output_info.actual_backend,"reportedBackend":info.output_backend,"engineSource":info.source,"queue":selected,"sameTrackIdAcrossProviders":["source-qq","source-ncm"]}))?)?;Ok::<_,anyhow::Error>(())}.await;*end.lock().unwrap()=Some(run);cx.update(|cx|cx.quit());}).detach();});
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe incomplete"))?
}
