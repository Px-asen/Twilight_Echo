//! Original package -> native settings controls -> parent worker RPC -> durable DB -> native notices.
//! All input is dispatched into a hidden fixture HWND and uses an isolated, retained profile.
use super::{lyrics_settings_probe::{click, frame, hidden, key}, *};
use gpui::AsyncApp;
use serde_json::{Value, json};
use twilight_core::twilight_db::{library::{TrackInput,upsert_tracks},personal::{list_playlists,get_playlist_items}};
use twilight_ui::workspaces::settings_workspace::PluginSettingsFormModel;

const ID:&str="com.github.iris-sci.playlist-bridge";
const PANEL:&str="plfile-settings";
struct FormPreview { form:PluginSettingsFormModel }
impl Render for FormPreview {
    fn render(&mut self,_:&mut Window,cx:&mut Context<Self>)->impl IntoElement {
        div().size_full().p(px(24.)).bg(gpui::rgb(0x17181a)).text_color(gpui::rgb(0xf7f7f2))
            .font(gpui::Font{family:cx.global::<ActiveThemeState>().palette.font_family.clone(),fallbacks:Some(gpui::FontFallbacks::from_fonts(vec!["MiSans".into(),"Microsoft YaHei UI".into()])),..Default::default()})
            .text_size(px(14.)).line_height(gpui::relative(1.65))
            .child(div().text_size(px(18.)).line_height(gpui::relative(1.18)).font_weight(gpui::FontWeight::BOLD).mb(px(4.)).child("歌单文件桥接"))
            .child(div().text_size(px(13.)).line_height(gpui::relative(1.65)).text_color(gpui::rgb(0xa1a3ab)).mb(px(18.)).child("把任意播放器保存的歌单导入为本地歌单"))
            .child(twilight_ui::workspaces::settings_workspace::PluginSettingsFormView::new("bridge-form-reference",self.form.clone()).w_full())
    }
}
async fn component(form:PluginSettingsFormModel,out:&std::path::Path,name:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    let h=cx.update(|cx|cx.open_window_sync(WindowOptions{show:false,focus:false,titlebar:None,
        window_bounds:Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.),px(0.)),size(px(1000.),px(960.))))),..Default::default()},|_,cx|cx.new(|_|FormPreview{form})))?;
    let raw=cx.update_window(h.into(),|_,window,_|{hidden(window)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(window).unwrap().0 as usize)})??;
    cx.background_executor().spawn(async move{super::settings_navigation_probe::size_hidden(raw,1000,960)}).await?;
    for _ in 0..5 {cx.update_window(h.into(),|_,window,cx|{hidden(window)?;window.simulate_next_frame(cx);window.refresh();window.draw(cx).clear(cx);Ok::<_,anyhow::Error>(())})??;cx.background_executor().timer(Duration::from_millis(35)).await;}
    cx.update_window(h.into(),|_,window,cx|{hidden(window)?;window.render_to_image()?.save(out.join(format!("gpui-form-{name}.png")))?;
        fs::write(out.join(format!("native-form-{name}.json")),serde_json::to_vec_pretty(&cx.global::<twilight_ui::audit::NativeUiAudit>().elements)?)?;
        window.remove_window();Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
fn audit(suffix:&str)->String {format!("settings-plugin-{ID}-{PANEL}-{suffix}")}
fn form(h:WindowHandle<TwilightDesktopApp>,cx:&mut AsyncApp)->anyhow::Result<PluginSettingsFormModel>{
    h.update(cx,|view,_,_|view.shared.lock().unwrap().settings_workspace.plugin_forms.iter().find(|form|form.plugin_id==ID).cloned())?
        .ok_or_else(||anyhow::anyhow!("settings form not loaded"))
}
async fn reachable(h:WindowHandle<TwilightDesktopApp>,id:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    for _ in 0..45 {
        frame(h,cx).await?;
        let (bounds,scroll)=cx.update(|cx|{
            let audit=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
            let bounds=audit.get(id).and_then(|rows|rows.first()).copied();
            let scroll=id.starts_with("plug-set-").then(||audit.get("plug-modal-settings-card-body-scroll").and_then(|rows|rows.first()).copied()).flatten();
            (bounds,scroll)
        });
        let Some(bounds)=bounds else{continue};let y=bounds[1]+bounds[3]/2.;
        let (top,bottom,position)=scroll.map_or((100.,930.,gpui::point(px(1030.),px(600.))),|r|(r[1]+4.,r[1]+r[3]-4.,gpui::point(px(r[0]+r[2]/2.),px(r[1]+r[3]/2.))));
        if (top..bottom).contains(&y){return Ok(())}
        cx.update_window(h.into(),|_,window,cx|{hidden(window)?;window.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{
            position,delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(if y>bottom{-140.}else{140.}))),..Default::default()
        }),cx);Ok::<_,anyhow::Error>(())})??;
    }
    anyhow::bail!("unreachable {id}")
}
async fn press(h:WindowHandle<TwilightDesktopApp>,id:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    reachable(h,id,cx).await?;click(h,id,cx)?;frame(h,cx).await
}
async fn settled(h:WindowHandle<TwilightDesktopApp>,cx:&mut AsyncApp)->anyhow::Result<()> {
    for _ in 0..40{frame(h,cx).await?;if !form(h,cx)?.busy{return Ok(())}}
    anyhow::bail!("settings command did not finish")
}
async fn type_text(h:WindowHandle<TwilightDesktopApp>,id:&str,value:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    press(h,id,cx).await?;
    key(h,"ctrl-a",cx)?;
    cx.update_window(h.into(),|_,window,cx|{hidden(window)?;
        for ch in value.chars() {
            window.dispatch_keystroke(gpui::Keystroke{key:ch.to_string(),key_char:Some(ch.to_string()),modifiers:Default::default()},cx);
        }
        Ok::<_,anyhow::Error>(())
    })??;
    frame(h,cx).await
}
async fn text_field(h:WindowHandle<TwilightDesktopApp>,field:&str,value:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    type_text(h,&audit(&format!("field-{field}")),value,cx).await?;
    anyhow::ensure!(form(h,cx)?.fields.iter().find(|f|f.key==field).unwrap().value==value,"native input did not update {field}");
    Ok(())
}
fn playlists(rt:&TwilightRuntime)->anyhow::Result<Value>{
    let mut rows=Vec::new();
    for playlist in list_playlists(rt.app().db())?.into_iter().filter(|p|!p.is_favorites_backing){
        let items=get_playlist_items(rt.app().db(),&playlist.id)?;
        rows.push(json!({"id":playlist.id,"name":playlist.name,"revision":playlist.revision,
            "tracks":items.iter().map(|item|item.track_id.clone()).collect::<Vec<_>>(),
            "occurrences":items.iter().map(|item|item.entry_id.clone()).collect::<Vec<_>>()}));
    }
    Ok(rows.into())
}
fn completed_imports(log:&std::path::Path)->anyhow::Result<usize> {
    Ok(fs::read_to_string(log)?.matches("已请求把 2 个歌单导入为本地歌单").count())
}
async fn imported(h:WindowHandle<TwilightDesktopApp>,rt:&TwilightRuntime,log:&std::path::Path,after:usize,cx:&mut AsyncApp)->anyhow::Result<()> {
    for _ in 0..60 {
        frame(h,cx).await?;
        let rows=playlists(rt)?;
        if completed_imports(log)?>after && rows.as_array().unwrap().len()==2 && rows.as_array().unwrap().iter().map(|r|r["tracks"].as_array().unwrap().len()).sum::<usize>()==3{return Ok(())}
    }
    anyhow::bail!("native import incomplete: {}",playlists(rt)?)
}
async fn modal_settled(h:WindowHandle<TwilightDesktopApp>,cx:&mut AsyncApp)->anyhow::Result<()> {
    for _ in 0..40 {
        frame(h,cx).await?;
        if let Some(twilight_shell::hub_pages::PluginModalState::Settings(state))=&super::plugins_controller::PLUGIN_OVERLAY_STORE.read().active_modal {
            anyhow::ensure!(state.error.is_none(),"plugin settings modal: {:?}",state.error);
            if !state.saving{return Ok(())}
        }
    }
    anyhow::bail!("plugin settings modal command did not finish")
}
fn snap(h:WindowHandle<TwilightDesktopApp>,rt:&TwilightRuntime,out:&std::path::Path,name:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    let (form,notices)=h.update(cx,|view,_,_|{
        let form=view.shared.lock().unwrap().settings_workspace.plugin_forms.iter().find(|form|form.plugin_id==ID).cloned();
        let notices=view.notice_store.to_host_model(false,true).visible.iter().map(|notice|json!({"kind":format!("{:?}",notice.kind),"message":notice.message.to_string()})).collect::<Vec<_>>();
        (form,notices)
    })?;
    cx.update_window(h.into(),|_,window,cx|{
        hidden(window)?;window.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;
        fs::write(out.join(format!("native-{name}.json")),serde_json::to_vec_pretty(&json!({"hidden":true,"form":form,"notices":notices,
            "pluginOverlay":super::plugins_controller::PLUGIN_OVERLAY_STORE.read().clone(),"playlists":playlists(rt)?,"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}

pub fn run(out:PathBuf)->anyhow::Result<()> {
    fs::create_dir(&out)?;let out=out.canonicalize()?;let raw=out.to_string_lossy();let out=PathBuf::from(raw.strip_prefix(r"\\?\").unwrap_or(&raw));
    let version=std::env::var("TWILIGHT_PLAYLIST_BRIDGE_VERSION").unwrap_or_else(|_|"2.0.1".into());
    let archive_bytes:&[u8]=match version.as_str(){
        "2.0.0"=>include_bytes!("../../twilight-plugins/tests/fixtures/playlist-bridge-2.0.0/plugin.tep"),
        "2.0.1"=>include_bytes!("../../twilight-plugins/tests/fixtures/playlist-bridge-2.0.1/plugin.tep"),
        _=>anyhow::bail!("unsupported playlist bridge probe version: {version}"),
    };
    let profile=out.join("profile");let music=out.join("Music");let lists=out.join("Playlists");fs::create_dir(&music)?;fs::create_dir(&lists)?;
    for name in ["A.flac","中文.flac"]{fs::write(music.join(name),"existence-only fixture; never decoded")?;}
    fs::write(lists.join("Evening.m3u8"),"#EXTM3U\n../Music/A.flac\n../Music/中文.flac\n../Music/missing.flac\n")?;
    fs::write(lists.join("Second.pls"),format!("[playlist]\nFile1={}\nNumberOfEntries=1\nVersion=2\n",music.join("A.flac").display()))?;
    let worker=std::env::var_os("TWILIGHT_TEST_PLUGIN_HOST").ok_or_else(||anyhow::anyhow!("fresh TWILIGHT_TEST_PLUGIN_HOST required"))?;
    unsafe{std::env::set_var("TWILIGHT_GPUI_PROFILE",&profile);windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE);}
    let executor=tokio::runtime::Runtime::new()?;
    let (rt,log_path)=executor.block_on(async{
        let mut config=twilight_core::TwilightRuntimeConfig::isolated(&profile,None);config.bundled_plugins_dir=None;
        let rt=TwilightRuntime::new(config)?;
        rt.app().update_settings(|settings|{settings.onboarding_completed=true;settings.watch_library=false;settings.online_lyrics_fallback=false;settings.smtc_enabled=false;})?;
        let mut tracks=(0..50_050).map(|i|TrackInput{id:format!("bridge:{i}"),title:format!("Track {i}"),artist:"Bridge".into(),source:"local".into(),file_path:out.join("Catalog").join(format!("{i}.flac")).to_string_lossy().into_owned(),..Default::default()}).collect::<Vec<_>>();
        for (i,name) in ["A.flac","中文.flac"].iter().enumerate(){tracks.push(TrackInput{id:format!("bridge:{}",50_050+i),title:name.to_string(),artist:"Bridge".into(),source:"local".into(),file_path:music.join(name).to_string_lossy().into_owned(),..Default::default()});}
        upsert_tracks(rt.app().db(),&tracks)?;
        let archive=out.join("original.tep");fs::write(&archive,archive_bytes)?;
        rt.plugin_manager().set_isolation_mode(twilight_core::twilight_plugins::PluginIsolationMode::StrictWorker);
        rt.plugin_manager().set_worker_exe_override(Some(worker.into()));
        rt.plugin_manager().install_tep_package(&archive,true).await?;
        let log_path=rt.plugin_manager().read_plugin_logs(ID,None).await?.0;
        Ok::<_,anyhow::Error>((rt,log_path))
    })?;
    let runtime_handle=executor.handle().clone();
    let result=Arc::new(Mutex::new(None));let done=result.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move|cx|{let mut active_window=None;let finish=async{
            let h=cx.update(|cx|{let mut options=main_window_options(cx);options.show=false;options.focus=false;
                cx.open_window_sync(options,|window,cx|cx.new(|cx|TwilightDesktopApp::new(None,window,cx)))})?;
            active_window=Some(h);
            let raw=cx.update_window(h.into(),|_,window,_|{hidden(window)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(window).unwrap().0 as usize)})??;
            cx.background_executor().spawn(async move{super::settings_navigation_probe::size_hidden(raw,1200,1000)}).await?;
            h.update(cx,|view,window,cx|{view.set_active_tool(Some(TitleBarTool::Settings),cx);view.dispatch_settings_event(AppEvent::SettingsTarget(SettingsSectionKey::System,Some("plugin-settings".into())),window,cx);view.handle_settings_domain_event(super::settings_controller::Event::System(twilight_ui::workspaces::settings_workspace::SystemSettingsCommand::TogglePluginSettings(true)),window,cx);})?;
            reachable(h,&audit("field-playlistDirs"),cx).await?;snap(h,&rt,&out,"empty",cx)?;
            component(form(h,cx)?,&out,"empty",cx).await?;
            press(h,&audit("field-encoding"),cx).await?;key(h,"down",cx)?;frame(h,cx).await?;
            anyhow::ensure!(form(h,cx)?.fields.iter().find(|f|f.key=="encoding").unwrap().value=="utf-8","native encoding keyboard selection failed");
            anyhow::ensure!(form(h,cx)?.open_select_key.is_some(),"keyboard navigation prematurely closed encoding popup");
            key(h,"home",cx)?;frame(h,cx).await?;key(h,"escape",cx)?;frame(h,cx).await?;
            anyhow::ensure!(form(h,cx)?.fields.iter().find(|f|f.key=="encoding").unwrap().value=="auto");
            anyhow::ensure!(form(h,cx)?.open_select_key.is_none(),"Escape did not close encoding popup");
            snap(h,&rt,&out,"encoding-keyboard",cx)?;
            text_field(h,"playlistDirs",&lists.to_string_lossy(),cx).await?;
            // Invoke with unsaved native form edits, exactly like the source button.
            let before=completed_imports(&log_path)?;
            press(h,&audit("action-importNow"),cx).await?;imported(h,&rt,&log_path,before,cx).await?;
            let first=playlists(&rt)?;snap(h,&rt,&out,"imported",cx)?;
            let notice=h.update(cx,|view,_,_|view.notice_store.to_host_model(false,true).visible.iter().any(|n|n.message.contains("2 个歌单导入 3 首")))?;
            anyhow::ensure!(notice,"successful durable import did not reach native toast");
            let before=completed_imports(&log_path)?;
            press(h,&audit("action-importNow"),cx).await?;imported(h,&rt,&log_path,before,cx).await?;anyhow::ensure!(playlists(&rt)?==first,"repeat import changed membership/revision");
            // Missing path remains in the request only after the actual switch changes.
            press(h,"settings-workspace-pform-plfile-settings-pf-skipMissing",cx).await?;
            let before=completed_imports(&log_path)?;
            press(h,&audit("action-importNow"),cx).await?;imported(h,&rt,&log_path,before,cx).await?;
            let notice=h.update(cx,|view,_,_|view.notice_store.to_host_model(false,true).visible.iter().any(|n|n.message.contains("1 首不在本地音乐库中")))?;
            anyhow::ensure!(notice,"missing track result did not reach native toast");snap(h,&rt,&out,"missing",cx)?;
            press(h,&audit("submit"),cx).await?;settled(h,cx).await?;
            let base=rt.clone();cx.background_executor().spawn(async move{runtime_handle.block_on(base.plugin_manager().restart_plugin(ID))}).await?;
            press(h,&audit("reload"),cx).await?;settled(h,cx).await?;
            anyhow::ensure!(form(h,cx)?.feedback.is_empty(),"reload failed: {}",form(h,cx)?.feedback);
            reachable(h,&audit("field-playlistDirs"),cx).await?;snap(h,&rt,&out,"reopened",cx)?;
            component(form(h,cx)?,&out,"reopened",cx).await?;
            anyhow::ensure!(form(h,cx)?.fields.iter().find(|f|f.key=="playlistDirs").unwrap().value==lists.to_string_lossy());
            press(h,&audit("reset"),cx).await?;settled(h,cx).await?;
            anyhow::ensure!(form(h,cx)?.fields.iter().find(|f|f.key=="playlistDirs").unwrap().value.is_empty());snap(h,&rt,&out,"reset",cx)?;
            // Plugin-center gear is a second production entry; it must accept button fields.
            h.update(cx,|view,_,cx|{view.navigate_to_page("plugins",cx);view.handle_plugins_domain_event(super::plugins_controller::Event::HydratePlugins,cx);view.handle_plugin_action(PluginAction::UpdateSearch("歌单文件桥接".into()),cx);})?;
            press(h,&format!("plug-set-{ID}"),cx).await?;modal_settled(h,cx).await?;snap(h,&rt,&out,"plugin-center-open",cx)?;
            reachable(h,"plug-set-action-importNow",cx).await?;snap(h,&rt,&out,"plugin-center",cx)?;
            type_text(h,"plug-set-field-playlistDirs",&lists.to_string_lossy(),cx).await?;
            if let Some(twilight_shell::hub_pages::PluginModalState::Settings(state))=&super::plugins_controller::PLUGIN_OVERLAY_STORE.read().active_modal {
                anyhow::ensure!(state.form.as_ref().unwrap().values.get("playlistDirs")==Some(&json!(lists)),"modal native input did not update playlistDirs");
            } else {anyhow::bail!("plugin settings modal closed while editing")}
            let before=completed_imports(&log_path)?;
            press(h,"plug-set-action-importNow",cx).await?;imported(h,&rt,&log_path,before,cx).await?;anyhow::ensure!(playlists(&rt)?==first);
            press(h,"plug-settings-reset",cx).await?;modal_settled(h,cx).await?;
            let persisted=rt.plugin_manager().settings_repository().get(ID,"config")?.unwrap();anyhow::ensure!(persisted["playlistDirs"]==json!([]),"modal reset did not clear config");
            snap(h,&rt,&out,"plugin-center-reset",cx)?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"archiveVersion":version,"worker":"strict-worker","libraryTracks":50_052,"first":first,"completedImports":completed_imports(&log_path)?,"keyboardEncoding":true,"repeatStable":true,"missingNotice":true,"unsavedImport":true,"restartRestored":true,"bothResetsSaved":true,"hidden":true,"noAudioPlayback":true}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;if let Err(error)=&finish {
            if let Some(h)=active_window {let _=snap(h,&rt,&out,"failure",cx);}
            let _=fs::write(out.join("failure.txt"),error.to_string());
        }*done.lock().unwrap()=Some(finish);cx.update(|cx|cx.quit());}).detach();
    });
    result.lock().unwrap().take().ok_or_else(||anyhow::anyhow!("playlist bridge probe incomplete"))?
}
