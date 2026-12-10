use super::lyrics_settings_probe::{click, frame, hidden, key};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use std::path::Path;
type H = WindowHandle<TwilightDesktopApp>;
fn snap(h: H, out: &Path, n: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let state=h.update(cx,|v,w,cx|{hidden(w)?;w.render_to_image()?.save(out.join(format!("gpui-{n}.png")))?;let host=v.dialogs_host.read(cx);let m=&host.model;let rt=v.runtime.as_ref().unwrap();
        let settings=rt.app().settings().snapshot();let scan=rt.app().scan_service().snapshot();let tracks=rt.app().db().read(|c|{let mut s=c.prepare("SELECT file_name FROM tracks ORDER BY file_name")?;Ok(s.query_map([],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?)})?;
        Ok::<_,anyhow::Error>(json!({"hidden":true,"open":m.active_dialog==Some(DialogKind::Import),"display":m.import_folders,"model":m.import_dialog,"persisted":settings.library_folders,"identification":settings.music_identification,"scan":scan,"tracks":tracks,"controls":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))
    })??;
    fs::write(
        out.join(format!("native-{n}.json")),
        serde_json::to_vec_pretty(&state)?,
    )?;
    Ok(state)
}
async fn opened(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    frame(h, cx).await?;
    click(h, "catalog-tools-trigger", cx)?;
    frame(h, cx).await?;
    click(h, "catalog-tools-导入音乐", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v.dialogs_host.read(cx).model.active_dialog
            == Some(DialogKind::Import))?,
        "catalog menu did not open import dialog"
    );
    Ok(())
}
async fn pick(h: H, folder: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |v, _, _| {
        v.stage_import_picker_for_probe(Ok(Some(vec![folder.to_string_lossy().into()])))
    })?;
    click(h, "import-add-folder", cx)?;
    frame(h, cx).await?;
    Ok(())
}
async fn closed(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, "import-close", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v.dialogs_host.read(cx).model.active_dialog
            != Some(DialogKind::Import))?
    );
    Ok(())
}
async fn scroll_body(h:H,cx:&mut AsyncApp)->anyhow::Result<()>{
    // The viewport center, away from the nested folder list and fixed footer.
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{position:gpui::point(px(630.),px(554.)),delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(-240.))),..Default::default()}),cx);Ok::<_,anyhow::Error>(())})??;
    frame(h,cx).await
}
fn wav(p: &Path) -> anyhow::Result<()> {
    let data = 48000u32 * 2 * 2;
    let mut b = b"RIFF".to_vec();
    b.extend((data + 36).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(48000u32.to_le_bytes());
    b.extend(192000u32.to_le_bytes());
    b.extend(4u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    b.resize(44 + data as usize, 0);
    fs::write(p, b)?;
    Ok(())
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("import-profile-")
        .tempdir_in(&out)?
        .keep();
    let library = out.parent().unwrap().join("library");
    for (dir, name) in [
        ("Selected", "Daybreak"),
        ("Skipped", "Do not import"),
        ("Retained", "Old root"),
    ] {
        let f = library.join(dir);
        fs::create_dir_all(&f)?;
        wav(&f.join(format!("{name}.wav")))?;
    }
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());cx.set_quit_mode(gpui::QuitMode::Explicit);
    cx.spawn(async move|cx|{let run=async{
        let (sel,skip,known)=(library.join("Selected"),library.join("Skipped"),library.join("Retained"));
        let rt=TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(profile.clone(),None))?;
        rt.app().update_settings(|s|{s.onboarding_completed=true;s.home_page_mode=twilight_core::settings::HomePageMode::Local;s.watch_library=false;s.smtc_enabled=false;s.software_volume=0.;s.online_lyrics_fallback=false;})?;
        let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1264.),px(727.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);v.runtime=Some(rt.clone());v.navigate_to_page("allSongs",cx);v}))})?;
        opened(h,cx).await?;let fresh=snap(h,&out,"empty",cx)?;anyhow::ensure!(fresh["model"]["metadataPending"]==true&&fresh["display"].as_array().unwrap().is_empty());
        pick(h,&sel,cx).await?;let draft=snap(h,&out,"draft",cx)?;anyhow::ensure!(draft["persisted"]==json!([])&&draft["scan"]["jobId"]==0&&draft["display"].as_array().unwrap().len()==1,"{draft}");
        key(h,"escape",cx)?;frame(h,cx).await?;anyhow::ensure!(h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.active_dialog!=Some(DialogKind::Import))?,"Escape did not discard draft");opened(h,cx).await?;let cancel=snap(h,&out,"cancelled",cx)?;anyhow::ensure!(cancel["display"]==json!([])&&cancel["tracks"]==json!([])&&cancel["persisted"]==json!([])&&cancel["scan"]["jobId"]==0);
        closed(h,cx).await?;rt.choose_metadata_setup(false).await?;rt.app().update_settings(|s|s.library_folders=vec![known.to_string_lossy().into()])?;
        opened(h,cx).await?;for _ in 0..25 {if h.update(cx,|v,_,cx|{let m=&v.dialogs_host.read(cx).model.import_dialog;!m.available_sources.is_empty()||m.metadata_read_failed})?{break}frame(h,cx).await?;}
        if h.update(cx,|v,_,cx|!v.dialogs_host.read(cx).model.import_dialog.available_sources.is_empty())?{
            click(h,"import-auto-enrich",cx)?;frame(h,cx).await?;let meta=snap(h,&out,"metadata-draft",cx)?;anyhow::ensure!(meta["model"]["autoEnrich"]==true&&meta["identification"]["newImports"]==false);
            closed(h,cx).await?;opened(h,cx).await?;anyhow::ensure!(!h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.import_dialog.auto_enrich)?);
        }
        pick(h,&sel,cx).await?;pick(h,&skip,cx).await?;click(h,"import-folder-check-0",cx)?;frame(h,cx).await?;click(h,"import-folder-check-2",cx)?;frame(h,cx).await?;let ready=snap(h,&out,"ready",cx)?;anyhow::ensure!(ready["model"]["selectedFolders"].as_array().unwrap().len()==1);
        // Pause the isolated SQLite writer before the first scan transaction: a real job
        // now stays running long enough to exercise close/reopen with no artificial scan status.
        let (hold,wait)=std::sync::mpsc::channel();let (started,got)=std::sync::mpsc::channel();let db=rt.app().db().clone();
        let barrier=std::thread::spawn(move||db.write(move |_|{started.send(()).unwrap();let _=wait.recv_timeout(Duration::from_secs(12));Ok(())}));
        got.recv_timeout(Duration::from_secs(3))?;click(h,"dlg-confirm",cx)?;frame(h,cx).await?;let job=rt.app().scan_service().snapshot();anyhow::ensure!(job.explicit_import&&job.roots.len()==1,"{job:?}");
        let busy=snap(h,&out,"running",cx)?;anyhow::ensure!(busy["persisted"].as_array().unwrap().len()==2);closed(h,cx).await?;opened(h,cx).await?;let active=snap(h,&out,"reopened-running",cx)?;anyhow::ensure!(active["model"]["scanning"]==true && active["model"]["availableSources"]==ready["model"]["availableSources"] && active["model"]["availableSources"].as_array().unwrap().len()==4,"reopening discarded source policy");
        scroll_body(h,cx).await?;let down=snap(h,&out,"scrolled-running",cx)?;
        let y=|r:&Value,id:&str|r["controls"][id][0][1].as_f64().unwrap();
        anyhow::ensure!(y(&down,"import-scan-pause")+12. <y(&active,"import-scan-pause") && (y(&down,"dlg-confirm")-y(&active,"dlg-confirm")).abs()<1.,"content did not scroll independently of the footer");
        click(h,"import-scan-pause",cx)?;frame(h,cx).await?;
        hold.send(())?;barrier.join().map_err(|_|anyhow::anyhow!("database barrier panicked"))??;
        for _ in 0..24 {frame(h,cx).await?;if rt.app().scan_service().snapshot().state==twilight_core::ScanJobState::Paused{break}}
        let paused=snap(h,&out,"paused",cx)?;anyhow::ensure!(paused["scan"]["state"]=="paused" && paused["tracks"]==json!([]) && paused["model"]["canContinue"]==true);
        click(h,"import-scan-resume",cx)?;
        for _ in 0..80{frame(h,cx).await?;if !rt.app().scan_service().snapshot().state.is_active(){break}}
        for _ in 0..4{frame(h,cx).await?;}let complete=snap(h,&out,"completed",cx)?;anyhow::ensure!(complete["tracks"]==json!(["Daybreak.wav"])&&complete["persisted"].as_array().unwrap().len()==2&&!complete["persisted"].to_string().contains("Skipped"),"{complete}");closed(h,cx).await?;opened(h,cx).await?;let reopened=snap(h,&out,"reopened",cx)?;anyhow::ensure!(reopened["display"].as_array().unwrap().len()==2);
        // A user-approved directory disappeared after selection. Admission failure may
        // not widen watch roots, replay the import, or disturb already committed tracks.
        let missing=tempfile::Builder::new().prefix("Unavailable-").tempdir_in(&library)?;pick(h,missing.path(),cx).await?;missing.close()?;
        click(h,"dlg-confirm",cx)?;frame(h,cx).await?;let failed=snap(h,&out,"failed",cx)?;
        anyhow::ensure!(failed["model"]["formError"].as_str().is_some_and(|s|s.contains("未完成")) && failed["tracks"]==complete["tracks"] && failed["persisted"]==complete["persisted"] && failed["scan"]["jobId"]==complete["scan"]["jobId"]);
        closed(h,cx).await?;opened(h,cx).await?;
        click(h,"import-folder-check-0",cx)?;frame(h,cx).await?;
        rt.app().db().write(|tx|{tx.execute_batch("CREATE TRIGGER fixture_import_disk_failure BEFORE INSERT ON tracks BEGIN SELECT RAISE(ABORT, '扫描写入中断'); END;")?;Ok(())})?;
        click(h,"dlg-confirm",cx)?;for _ in 0..24{frame(h,cx).await?;if rt.app().scan_service().snapshot().state==twilight_core::ScanJobState::Failed{break}}
        frame(h,cx).await?;let disk_failure=snap(h,&out,"worker-failed",cx)?;
        anyhow::ensure!(disk_failure["scan"]["state"]=="failed"&&disk_failure["model"]["canContinue"]==true&&disk_failure["tracks"]==complete["tracks"],"did not surface failed SQLite commit");
        rt.app().db().write(|tx|{tx.execute_batch("DROP TRIGGER fixture_import_disk_failure")?;Ok(())})?;
        scroll_body(h,cx).await?;click(h,"import-scan-resume",cx)?;for _ in 0..24{frame(h,cx).await?;if rt.app().scan_service().snapshot().state==twilight_core::ScanJobState::Completed{break}}
        frame(h,cx).await?;let retried=snap(h,&out,"retried",cx)?;
        anyhow::ensure!(retried["scan"]["state"]=="completed"&&retried["scan"]["jobId"]==disk_failure["scan"]["jobId"]&&retried["tracks"]==complete["tracks"]);
        closed(h,cx).await?;opened(h,cx).await?;
        key(h,"tab",cx)?;frame(h,cx).await?;key(h,"enter",cx)?;
        cx.update_window(h.into(),|_,w,cx|{
            hidden(w)?;
            w.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent{keystroke:gpui::Keystroke::parse("enter")?}),cx);
            Ok::<_,anyhow::Error>(())
        })??;frame(h,cx).await?;
        anyhow::ensure!(h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.active_dialog!=Some(DialogKind::Import))?,"Tab → Enter did not activate close");
        h.update(cx,|_,w,_|w.remove_window())?;fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"profile":profile,"tracks":complete["tracks"],"settings":complete["persisted"],"scope":job.roots,"mode":job.mode,"job":job.job_id}))?)?;
        Ok::<_,anyhow::Error>(())}.await;*done.lock().unwrap()=Some(run);cx.update(|cx|cx.quit());}).detach();});
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("import probe incomplete"))?
}
