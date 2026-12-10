//! Authenticated, loopback WebDAV; exercise a real hidden Windows player with Bridge PCM only.
use super::{
    lyrics_settings_probe::{click, frame, hidden},
    *,
};
use anyhow::{Context as _, ensure};
use gpui::AsyncApp;
use serde_json::{Value, json};
use std::path::Path;
use twilight_shell::hub_pages::{NetworkAuthKind, NetworkViewMode};
type H = WindowHandle<TwilightDesktopApp>;
use NetworkSourcesAction as A;

async fn wait(
    h: H,
    cx: &mut AsyncApp,
    label: &str,
    ok: impl Fn(&NetworkSourcesPageModel) -> bool,
) -> anyhow::Result<()> {
    let start = Instant::now();
    loop {
        frame(h, cx).await?;
        let (done, error, notice, rows) = h.update(cx, |v, _, _| {
            let g = v.shared.lock().unwrap();
            let m = &g.network_sources;
            (
                ok(m) && !m.loading,
                m.error.clone(),
                m.notice.clone(),
                m.entries.len(),
            )
        })?;
        if done {
            return Ok(());
        }
        ensure!(
            start.elapsed() < Duration::from_secs(12),
            "{label}: {error:?} / {notice:?}; rows={rows}"
        )
    }
}
fn act(h: H, cx: &mut AsyncApp, a: A) -> anyhow::Result<()> {
    h.update(cx, |v, _, cx| v.handle_network_action(a, cx))?;
    Ok(())
}
fn snap(h: H, cx: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn queue(rt: &TwilightRuntime) -> anyhow::Result<Value> {
    let pb = rt.app().playback();
    let w = pb.snapshot().window.context("no queue")?;
    let rows =
        twilight_core::twilight_db::queue::read_queue_page(rt.app().db(), &w.queue.id, 0, 500)?;
    Ok(
        json!({"queue":w.queue.id,"current":w.current.as_ref().map(|e|e.entry_id.clone()),"tracks":rows.items.iter().map(|r|{let v:Value=serde_json::from_str(r.snapshot_json.as_deref().unwrap()).unwrap();json!({"id":r.track_id,"entry":r.entry_id,"title":v["title"],"artist":v["artist"],"album":v["album"]})}).collect::<Vec<_>>()}),
    )
}
async fn pcm(rt: &TwilightRuntime, cx: &mut AsyncApp) -> anyhow::Result<f64> {
    let e = &rt.app().playback().native().unwrap().engine;
    let start = Instant::now();
    let mut signal = Vec::new();
    let mut rate = 0;
    loop {
        ensure!(e.playback_info()?.output_info.actual_backend == "bridge-pcm");
        if let Some(p) = e.pull_bridge_pcm_timeline(2048, 2, 16384)? {
            let c = p.pcm_info.channels as usize;
            rate = p.pcm_info.sample_rate;
            if c > 0 {
                signal.extend(p.pcm_samples.iter().step_by(c).copied());
            }
        }
        if signal.iter().filter(|v| v.abs() > 0.025).count() > 3500 {
            break;
        }
        ensure!(start.elapsed() < Duration::from_secs(12), "no network PCM");
        cx.background_executor()
            .timer(Duration::from_millis(14))
            .await;
    }
    let at = signal.iter().position(|v| v.abs() > 0.01).unwrap();
    let z = signal[at..]
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] <= 0. && w[1] > 0.)
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    let hz = (z.len() - 1) as f64 * rate as f64 / (z.last().unwrap() - z[0]) as f64;
    ensure!((hz - 440.).abs() < 3., "wrong WAV: {hz}");
    Ok(hz)
}
async fn indexed(rt:&Arc<TwilightRuntime>,cx:&mut AsyncApp)->anyhow::Result<Vec<twilight_core::twilight_network::NetworkEntry>>{
    let r=rt.clone();Ok(gpui_tokio::Tokio::spawn(cx,async move{r.network_sources().indexed_audio().await}).await??)
}
pub fn run(phase: &str, root: PathBuf, port: u16) -> anyhow::Result<()> {
    let phase = phase.to_owned();
    let out = root.join(&phase);
    fs::create_dir(&out)?;
    let profile = root.join("profile");
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
    }
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&profile, None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(profile.join("none"));
    cfg.native_engine = Some(Arc::new(twilight_core::tae::Engine::new()?));
    let ex = tokio::runtime::Runtime::new()?;
    let rt = ex.block_on(async { TwilightRuntime::new(cfg) })?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.watch_library = false;
        s.smtc_enabled = false;
    })?;
    let output = twilight_core::tae::OutputConfig {
        output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    let pb = rt.app().playback();
    let n = pb.native().unwrap();
    n.engine.set_output_backend(&output.output)?;
    n.engine.set_output_device(&output.device_id)?;
    n.engine.set_output_config(&output)?;
    pb.apply_output_config(output)?;
    let end = rt.clone();
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());cx.set_quit_mode(gpui::QuitMode::Explicit);SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
 cx.spawn(async move|cx|{let val=async{
 let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.),px(0.)),size(px(1200.),px(810.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
 h.update(cx,|v,_,cx|v.navigate_to_page("network",cx))?;act(h,cx,A::RefreshProfiles)?;wait(h,cx,"refresh",|_|true).await?;
 if phase=="settled"{let m=h.update(cx,|v,_,_|v.shared.lock().unwrap().network_sources.clone())?;ensure!(m.profiles.is_empty()&&m.library_entries.is_empty());snap(h,cx,&out,"empty")?;fs::write(out.join("receipt.json"),"{\"profiles\":0,\"index\":0}")?;return Ok(())}
 if phase=="create"{
 act(h,cx,A::ToggleCreateForm)?;frame(h,cx).await?;snap(h,cx,&out,"protocols")?;act(h,cx,A::SelectAuthKind(NetworkAuthKind::Password))?;
 for(f,value)in [("name","海边音乐库".to_owned()),("host",format!("http://127.0.0.1:{port}")),("rootPath","/".into()),("username","nas-fixture".into()),("password","only-for-local-nas".into())]{act(h,cx,A::UpdateFormField{field:f,value})?}
 act(h,cx,A::SaveProfile)?;wait(h,cx,"save",|m|m.profiles.len()==1 && !m.form.show_create_form).await?;
 }
 let id=h.update(cx,|v,_,_|v.shared.lock().unwrap().network_sources.profiles.first().map(|p|p.id.clone()))?.context("missing saved profile")?;
 let net=rt.network_sources();
 act(h,cx,A::EnterBrowse(id.clone()))?;wait(h,cx,"authenticated root",|m|m.browsing_profile_id.is_some()&&m.entries.iter().any(|e|e.name=="Archive")).await?;
 act(h,cx,A::NavigatePath("/Archive".into()))?;wait(h,cx,"first directory page",|m|m.entries.len()==200&&m.has_more_entries&&m.current_path=="/Archive").await?;
 if phase=="reopen"{
 let count=indexed(&rt,cx).await?.len();ensure!(count==207,"index persisted: {count}");snap(h,cx,&out,"restored")?;
 act(h,cx,A::SwitchView(NetworkViewMode::Library))?;act(h,cx,A::UpdateLibraryQuery("Other.wav".into()))?;wait(h,cx,"removal candidate",|m|m.library_entries.len()==1).await?;
 let dropped=h.update(cx,|v,_,_|v.shared.lock().unwrap().network_sources.library_entries[0].id.clone())?;
 act(h,cx,A::RemoveLibraryEntry(dropped))?;wait(h,cx,"incidental index entry removed without confirmation",|m|m.confirmation.is_none()&&m.library_entries.is_empty()).await?;
 ensure!(indexed(&rt,cx).await?.len()==206);
 act(h,cx,A::SwitchView(NetworkViewMode::Profiles))?;act(h,cx,A::EnterBrowse(id.clone()))?;wait(h,cx,"browse again",|m|m.current_path=="/").await?;act(h,cx,A::NavigatePath("/Other".into()))?;wait(h,cx,"remote file retained",|m|m.entries.iter().any(|e|e.name=="Other.wav")).await?;
 act(h,cx,A::ImportDirectoryToLibrary)?;wait(h,cx,"restore index",|m|m.notice.as_deref().is_some_and(|s|s.contains("207 首"))).await?;

 act(h,cx,A::LeaveBrowse)?;frame(h,cx).await?;click(h,"net-del-0",cx)?;wait(h,cx,"request delete",|m|m.confirmation.is_some()).await?;snap(h,cx,&out,"delete-confirm")?;
 click(h,"net-confirm-commit",cx)?;wait(h,cx,"confirmed delete",|m|m.confirmation.is_none()&&m.profiles.is_empty()&&m.library_entries.is_empty()).await?;
 ensure!(indexed(&rt,cx).await?.is_empty());
 let nas=rt.app().paths().data_dir.join("network-sources");
 for f in ["profiles.json","profiles.json.bak","library.json","library.json.bak"] {
     let content=fs::read_to_string(nas.join(f))?;ensure!(!content.contains(&id),"deleted source persisted in {f}");
 }
 fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"reopenedIndex":count,"removedProfile":id,"remoteFilesUntouched":true,"indexedEntryRemovalNeedsNoConfirmation":true,"deletedSourceAbsentFromRecoveryCopies":true}))?)?;return Ok(())}
 snap(h,cx,&out,"first-page")?;act(h,cx,A::LoadMoreEntries)?;wait(h,cx,"last page",|m|m.entries.len()==206&&!m.has_more_entries).await?;
 act(h,cx,A::ToggleBookmark("/Archive".into()))?;wait(h,cx,"bookmark",|m|m.profiles[0].bookmarks.iter().any(|p|p=="/Archive")).await?;
 act(h,cx,A::ImportDirectoryToLibrary)?;wait(h,cx,"recursive import",|m|m.library_entries.len()==200&&m.library_has_more).await?;
 let rows=indexed(&rt,cx).await?;ensure!(rows.len()==206,"discovered {}",rows.len());
 act(h,cx,A::NavigatePath("/Other".into()))?;wait(h,cx,"other root",|m|m.current_path=="/Other"&&m.entries.len()==1).await?;
 act(h,cx,A::ImportDirectoryToLibrary)?;wait(h,cx,"additional root",|m|m.notice.as_deref().is_some_and(|s|s.contains("共 207 首"))).await?;
 act(h,cx,A::SwitchView(NetworkViewMode::Library))?;act(h,cx,A::LoadMoreLibrary)?;wait(h,cx,"all indexed",|m|m.library_entries.len()==207).await?;act(h,cx,A::UpdateLibraryQuery("201".into()))?;wait(h,cx,"filter",|m|m.library_entries.len()==1).await?;snap(h,cx,&out,"filtered")?;
 let s=indexed(&rt,cx).await?;let get=|name:&str|s.iter().find(|e|e.name==name).unwrap().clone();let a=get("Track_001.wav");let b=get("Track_002.wav");let c=get("Track_201.wav");
 act(h,cx,A::UpdateLibraryQuery("".into()))?;act(h,cx,A::PlayEntry(a.id.clone()))?;wait(h,cx,"single play",|m|m.notice.as_deref()==Some("已开始播放")).await?;
 let hz=pcm(&rt,cx).await?;let single=queue(&rt)?;ensure!(single["tracks"].as_array().unwrap().len()==1 && single["tracks"][0]["title"]=="Track_001" && single["tracks"][0]["artist"]=="海边音乐库","{single}");
 act(h,cx,A::EnqueueEntry(b.id.clone()))?;wait(h,cx,"enqueue",|m|m.notice.as_deref()==Some("已加入队列")).await?;let appended=queue(&rt)?;ensure!(appended["current"]==single["current"]&&appended["tracks"].as_array().unwrap().len()==2);
 act(h,cx,A::PlayEntry(c.id.clone()))?;wait(h,cx,"replace play",|m|m.notice.as_deref()==Some("已开始播放")).await?;let selected=queue(&rt)?;ensure!(selected["tracks"].as_array().unwrap().len()==1&&selected["tracks"][0]["title"]=="Track_201");
 act(h,cx,A::SwitchView(NetworkViewMode::Profiles))?;act(h,cx,A::EnterBrowse(id.clone()))?;wait(h,cx,"root",|m|m.current_path=="/").await?;act(h,cx,A::NavigatePath("/Archive".into()))?;wait(h,cx,"first page again",|m|m.entries.len()==200).await?;
 act(h,cx,A::PlayAllDirectory)?;wait(h,cx,"play every page",|m|m.notice.as_deref().is_some_and(|s|s.contains("205 首"))).await?;let all=queue(&rt)?;ensure!(all["tracks"].as_array().unwrap().len()==205);rt.app().playback().pause()?;
 let keep=net.cache().cache_path_for_entry(&a)?;let drop_file=net.cache().cache_path_for_entry(&c)?;let r=rt.clone();let aa=a.clone();let cc=c.clone();gpui_tokio::Tokio::spawn(cx,async move{r.network_sources().resolve_playback(&aa,true).await?;r.network_sources().resolve_playback(&cc,true).await?;Ok::<_,anyhow::Error>(())}).await??;ensure!(keep.is_file()&&drop_file.is_file());
 // The title bar owns in-page back until it reaches the profile root.
 h.update(cx,|v,w,cx|v.handle_shell_action(ShellAction::NavigateBack,w,cx))?;
 wait(h,cx,"directory back",|m|m.current_path=="/" && m.browsing_profile_id.is_some()&&m.entries.len()==2).await?;
 h.update(cx,|v,w,cx|v.handle_shell_action(ShellAction::NavigateBack,w,cx))?;
 wait(h,cx,"root back",|m|m.browsing_profile_id.is_none()&&m.current_path=="/").await?;
 act(h,cx,A::RefreshProfiles)?;wait(h,cx,"usage",|m|m.cache_status.total_bytes>0).await?;click(h,"net-clear-cache",cx)?;wait(h,cx,"ask clear",|m|m.confirmation.is_some()).await?;snap(h,cx,&out,"clear-confirm")?;click(h,"net-confirm-cancel",cx)?;wait(h,cx,"cancel clear",|m|m.confirmation.is_none()).await?;ensure!(keep.is_file()&&drop_file.is_file()&&queue(&rt)?==all);
 click(h,"net-clear-cache",cx)?;frame(h,cx).await?;click(h,"net-confirm-commit",cx)?;wait(h,cx,"clear complete",|m|m.confirmation.is_none()&&m.notice.as_deref().is_some_and(|s|s.contains("已释放"))).await?;
 ensure!(keep.is_file()&&!drop_file.exists()&&indexed(&rt,cx).await?.len()==207&&queue(&rt)?==all,"cache clear crossed media boundary");
 act(h,cx,A::LeaveBrowse)?;frame(h,cx).await?;click(h,"net-del-0",cx)?;frame(h,cx).await?;click(h,"net-confirm-cancel",cx)?;wait(h,cx,"cancel deletion",|m|m.profiles.len()==1&&m.confirmation.is_none()).await?;
 ensure!(indexed(&rt,cx).await?.len()==207&&queue(&rt)?==all);snap(h,cx,&out,"retained")?;
 fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"directoryPages":[200,6],"library":207,"first":single,"afterEnqueue":appended,"afterPlay":selected,"directoryTracks":205,"audioHz":hz,"cache":{"currentKept":true,"otherRemoved":true},"deletedOnCancel":false,"directoryBack":["/Archive","/","sources"]}))?)?;Ok::<_,anyhow::Error>(())}.await;*done.lock().unwrap()=Some(val);cx.update(|cx|cx.quit());}).detach();});
    ex.block_on(end.shutdown_async())?;
    result.lock().unwrap().take().context("missing receipt")?
}
