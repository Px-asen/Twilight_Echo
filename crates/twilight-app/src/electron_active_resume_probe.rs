use super::*;
pub(in super::super) fn run_electron(out: PathBuf) -> anyhow::Result<()> {
    use std::os::windows::process::CommandExt;
    let root = PathBuf::from(
        std::env::args_os()
            .nth(3)
            .ok_or_else(|| anyhow::anyhow!("original fixture directory required"))?,
    )
    .canonicalize()?;
    if std::env::args().nth(4).as_deref() != Some("--child") {
        fs::create_dir(&out)?;
        let dest = out.canonicalize()?;
        let temp = tempfile::tempdir_in(&dest)?;
        let exe = std::env::current_exe()?;
        for (kind, stage) in [
            ("sql", "first"),
            ("sql", "used"),
            ("split", "first"),
            ("backup", "first"),
        ] {
            let source = root.join(kind);
            let f: Value = serde_json::from_slice(&fs::read(source.join("fixture-origin.json"))?)?;
            anyhow::ensure!(
                f["writer"] == "original-library-and-session-storage" && f["kind"] == kind,
                "expected isolated original writer receipt"
            );
            let before = inventory(&source)?;
            let profile = temp.path().join(kind);
            let status = Command::new(&exe)
                .args([
                    dest.as_os_str(),
                    "electron-active-queue".as_ref(),
                    source.as_os_str(),
                    "--child".as_ref(),
                    profile.as_os_str(),
                    stage.as_ref(),
                ])
                .creation_flags(0x08000000)
                .status()?;
            anyhow::ensure!(status.success(), "original {kind}/{stage}: {status}");
            anyhow::ensure!(
                before == inventory(&source)?,
                "original fixture was modified"
            );
        }
        return Ok(());
    }
    let profile = PathBuf::from(std::env::args_os().nth(5).unwrap());
    let stage = std::env::args().nth(6).unwrap();
    let expected: Value = serde_json::from_slice(&fs::read(root.join("fixture-origin.json"))?)?;
    let kind = expected["kind"].as_str().unwrap().to_owned();
    let sub = out.join(format!("{kind}-{stage}"));
    fs::create_dir(&sub)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = open(&profile, true, false, Some(&root), &io)?;
    io.block_on(rt.choose_metadata_setup(false))?;
    let done = Arc::new(Mutex::new(None));
    let complete = done.clone();
    gpui_platform::application().run(move|c|{
        gpui_tokio::init(c);c.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(c).unwrap();c.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(c);
        c.spawn(async move|cx|{let run=async{
            let h=cx.update(|c|{let mut o=main_window_options(c);o.show=false;o.focus=false;c.open_window_sync(o,|w,c|c.new(|c|TwilightDesktopApp::new(None,w,c)))})?;
            frame(h,cx).await?;let queue=capture_rows(&rt)?;let clk=rt.app().playback().snapshot().clock;
            let old=&expected["expected"];anyhow::ensure!(queue["rows"]==old["rows"]&&queue["index"]==old["index"]&&queue["current"]=="b-selected"&& (old["id"].is_null()||queue["queue"]==old["id"]),"Electron active selection not adopted: {queue}");
            anyhow::ensure!(clk.state==State::Paused && (clk.position-if stage=="used"{0.625}else{0.25}).abs()<0.01,"wrong cold position {}",clk.position);
            let engine=rt.app().playback().native().unwrap().engine.playback_info()?;anyhow::ensure!(engine.duration<=0.001 && engine.output_info.actual_backend=="bridge-pcm","cold start should not load or open a physical endpoint");
            click(h,"pb-queue",cx)?;frame(h,cx).await?;snap(h,cx,&sub,"cold")?;click(h,"pb-queue",cx)?;frame(h,cx).await?;
            let mut result=json!({"kind":kind,"stage":stage,"native":queue,"original":old,"pausedAt":clk.position,"coldDecoderDuration":engine.duration,"output":engine.output_info.actual_backend});
            if stage=="first" && kind!="backup" {auth(&rt)?;rt.app().playback().set_volume(0.8)?;click(h,"pb-play-pause",cx)?;result["pcm"]=signal(&rt,BI,330.,cx).await?;snap(h,cx,&sub,"playing")?;rt.app().playback().pause()?;rt.app().playback().seek(0.625)?;rt.app().playback().save_playback_session(PlaybackResumeMode::TrackAndPosition)?;}
            fs::write(sub.join("receipt.json"),serde_json::to_vec_pretty(&result)?)?;Ok::<_,anyhow::Error>(())
        }.await;let rr=rt.clone();let _=gpui_tokio::Tokio::spawn(cx,async move{rr.shutdown_async().await}).await;*complete.lock().unwrap()=Some(run);cx.update(|c|c.quit());}).detach();
    });
    done.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("missing completion"))?
}
fn inventory(dir: &Path) -> anyhow::Result<Vec<(String, u64, std::time::SystemTime)>> {
    let mut found = vec![];
    for e in fs::read_dir(dir)? {
        let e = e?;
        let m = e.metadata()?;
        if m.is_file() {
            found.push((
                e.file_name().to_string_lossy().into_owned(),
                m.len(),
                m.modified()?,
            ));
        }
    }
    found.sort();
    Ok(found)
}
