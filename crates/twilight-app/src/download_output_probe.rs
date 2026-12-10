//! Drive actual download-preference controls, then read output from the normal download service.
use super::{
    lyrics_settings_probe::{anchor, click, frame, hidden},
    *,
};
use anyhow::{Context as _, ensure};
use gpui::AsyncApp;
use serde_json::{Value, json};
use twilight_core::hub::provider_downloads::{ProviderDownloadQuality, ProviderDownloadStatus};

type H = WindowHandle<TwilightDesktopApp>;
fn shot(h: H, cx: &mut AsyncApp, out: &std::path::Path, id: &str) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{id}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn task(rt: &Arc<TwilightRuntime>, cx: &mut AsyncApp, key: &str) -> anyhow::Result<Value> {
    let r = rt.clone();
    let key = key.to_owned();
    gpui_tokio::Tokio::spawn(cx,async move{
        let cover=r.artwork().grant("http://jacket.example/output.png").context("test artwork grant")?;
        let t=r.downloads().create("outputfixture".into(),json!({"id":key,"title":"夜曲","artist":"海边","album":"月光","cover":cover}),ProviderDownloadQuality::Lossless,None).await?;
        let start=Instant::now();
        loop{
            let t=r.downloads().get(&t.id)?;
            if t.status.is_terminal(){
                ensure!(t.status==ProviderDownloadStatus::Completed,"download: {:?}",t.error);
                let path=t.target_path.context("missing output")?;
                let data=twilight_core::twilight_media::tags::read_audio_metadata(&path,true)?;
                return Ok::<_,anyhow::Error>(json!({"file":path.file_name().unwrap().to_string_lossy(),"title":data.title,"artist":data.artist,"album":data.album,"lyrics":data.embedded_lyrics,"cover":data.cover.is_some(),"quality":t.actual_quality,"verified":t.quality_verified,"warning":t.warning}));
            }
            ensure!(start.elapsed()<Duration::from_secs(18),"download timed out");
            tokio::time::sleep(Duration::from_millis(35)).await;
        }
    }).await?
}
pub fn run(package: PathBuf, out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir(&out)?;
    let profile = out.join("profile");
    let files = out.join("audio");
    fs::create_dir(&files)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
    }
    let exec = tokio::runtime::Runtime::new()?;
    let rt = exec.block_on(async {
        let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
        cfg.auto_activate_bundled_providers = false;
        cfg.bundled_plugins_dir = Some(profile.join("none"));
        let port = fs::read_to_string(package.join("proxy-port"))?
            .trim()
            .parse::<u16>()?;
        use twilight_core::twilight_plugins::proxy::{ProxyConfig, ProxyMode};
        cfg.proxy = Some(ProxyConfig {
            mode: ProxyMode::Custom,
            custom_url: Some(format!("http://127.0.0.1:{port}")),
            no_proxy: Some("localhost,127.0.0.1".into()),
            ..Default::default()
        });
        let rt = TwilightRuntime::new(cfg)?;
        rt.app().update_settings(|s| {
            s.download_folder = files.to_string_lossy().into_owned();
            s.onboarding_completed = true;
            s.watch_library = false;
            s.smtc_enabled = false;
        })?;
        rt.plugin_manager()
            .install_dev_directory(&package, true)
            .await?;
        rt.plugin_manager()
            .ensure_plugin_active("com.example.output-fixture")
            .await?;
        Ok::<_, anyhow::Error>(rt)
    })?;
    let end = rt.clone();
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move|cx|{
      gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());cx.set_quit_mode(gpui::QuitMode::Explicit);
      SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
      cx.spawn(async move|cx|{let r=async{
        let h=cx.update(|cx|{
            let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.),px(0.)),size(px(1280.),px(900.)))));
            cx.open_window_sync(o,|w,cx|cx.new(|cx|{
                let mut v=TwilightDesktopApp::new(None,w,cx);v.set_active_tool(Some(TitleBarTool::Settings),cx);v.refresh_settings_projection();v.shared.lock().unwrap().settings_workspace.active_section=SettingsSectionKey::Storage;v
            }))
        })?;
        let hwnd=h.update(cx,|_,w,_|crate::capture::extract_window_hwnd(w).unwrap().0 as usize)?;cx.background_executor().spawn(async move{super::settings_navigation_probe::size_hidden(hwnd,1280,900)}).await?;
        frame(h,cx).await?;anchor(h,"download-naming",cx).await?;shot(h,cx,&out,"default")?;
        let plain=task(&rt,cx,"plain").await?;ensure!(plain["file"]=="来自音源.flac","{plain}");
        let raw=fs::read(package.join("sample.flac"))?;ensure!(fs::read(files.join("来自音源.flac"))?==raw,"tagged a default download");
        ensure!(fs::read_dir(&files)?.count()==1,"default should not write sidecars");
        let callcount=||rt.plugin_manager().settings_repository().get("com.example.output-fixture","lyricsCalls");ensure!(callcount()?.is_none(),"requested lyrics with both options off");
        click(h,"settings-workspace-dl-naming-trigger",cx)?;frame(h,cx).await?;
        click(h,"settings-workspace-dl-naming-opt-2",cx)?;frame(h,cx).await?;
        click(h,"settings-workspace-dl-meta",cx)?;frame(h,cx).await?;
        click(h,"settings-workspace-dl-lyrics",cx)?;frame(h,cx).await?;
        let pref=rt.app().settings().snapshot().download_preferences;ensure!(pref.naming.as_str()=="title-artist"&&pref.embed_metadata&&pref.save_lyrics,"preferences not changed: {pref:?}");
        shot(h,cx,&out,"configured")?;
        let rich=task(&rt,cx,"rich").await?;ensure!(rich["file"]=="夜曲 - 海边.flac" && rich["title"]=="夜曲"&&rich["lyrics"]=="[00:01.00]月光" && rich["cover"]==true,"{rich}");
        ensure!(rich["verified"]==true && rich["quality"]=="lossless","{rich}");
        for (suffix,text) in [("lrc","[00:01.00]月光"),("translated.lrc","[00:01.00]Moonlight"),("yrc","[1000,500](1000,500,0)光")]{ensure!(fs::read_to_string(files.join(format!("夜曲 - 海边.{suffix}")))?==text);}
        fs::write(files.join("夜曲 - 海边 (1).lrc"),"自己的歌词")?;
        let collision=task(&rt,cx,"collision").await?;ensure!(collision["file"]=="夜曲 - 海边 (1).flac" && collision["warning"].as_str().unwrap_or("").contains("已有文件已保留"),"{collision}");
        ensure!(fs::read_to_string(files.join("夜曲 - 海边 (1).lrc"))?=="自己的歌词");
        let before:std::collections::BTreeSet<_>=fs::read_dir(&files)?.map(|e|e.unwrap().file_name()).collect();
        let rr=rt.clone();
        gpui_tokio::Tokio::spawn(cx,async move{
            for (key,expected) in [("slow",ProviderDownloadStatus::Cancelled),("broken",ProviderDownloadStatus::Failed)]{
                let t=rr.downloads().create("outputfixture".into(),json!({"id":key,"title":key,"artist":"test"}),ProviderDownloadQuality::Lossless,None).await?;
                let start=Instant::now();
                loop{let s=rr.downloads().get(&t.id)?;if s.status.is_terminal(){ensure!(s.status==expected,"invalid terminal status for {key}: {:?}",s.status);break}
                    if key=="slow"&&s.status==ProviderDownloadStatus::Downloading{rr.downloads().cancel(&t.id).await?;}
                    ensure!(start.elapsed()<Duration::from_secs(8),"stalled {key}");tokio::time::sleep(Duration::from_millis(12)).await;
                }
            }
            Ok::<_,anyhow::Error>(())
        }).await??;
        let after:std::collections::BTreeSet<_>=fs::read_dir(&files)?.map(|e|e.unwrap().file_name()).collect();
        ensure!(before==after,"failed/cancelled transfer changed the download directory");
        fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"default":plain,"configured":rich,"collision":collision,"preferences":pref,"lyricsCalls":callcount()?,"defaultByteExact":true,"cancelAndSizeFailureLeftNoFiles":true,"keptExistingSidecar":true}))?)?;
        Ok::<_,anyhow::Error>(())}.await;*done.lock().unwrap()=Some(r);cx.update(|cx|cx.quit());}).detach();
    });
    exec.block_on(end.shutdown_async())?;
    result
        .lock()
        .unwrap()
        .take()
        .context("download probe did not run")?
}
