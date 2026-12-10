//! Native entity, actual installed package, SQLite and Bridge PCM in one hidden window.
use super::lyrics_settings_probe::{frame, hidden, key};
use super::*;
use gpui::AsyncApp;
use serde_json::{Value, json};
use twilight_core::hub::rhine::PLUGIN_ID;
use twilight_pages::rhine::{ReadingMode, RhineAction as A};
type H = WindowHandle<TwilightDesktopApp>;
#[path = "rhine_console_probe.rs"]
mod console;

fn copy_package(source: &std::path::Path, destination: &std::path::Path) -> anyhow::Result<()> {
    fs::create_dir(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() { copy_package(&entry.path(), &target)?; }
        else { fs::copy(entry.path(), target)?; }
    }
    Ok(())
}

fn take_caption(h: H, cx: &mut AsyncApp) -> anyhow::Result<rhine_window::Command> {
    let q = h.update(cx, |app, _, _| app.event_queue.clone())?;
    let mut q = q.lock().unwrap();
    let positions = q.iter().enumerate().filter_map(|(i, event)| matches!(event, AppEvent::RhineWindow(_)).then_some(i)).collect::<Vec<_>>();
    anyhow::ensure!(positions.len() == 1, "caption must dispatch once: {positions:?}");
    let AppEvent::RhineWindow(command) = q.remove(positions[0]) else { unreachable!() };
    Ok(command)
}

/// Read back native caption commands before the event ticker can invoke window operations.
/// The Back command is then consumed by the production controller below.
fn caption_click(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<rhine_window::Command> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        let [x, y, width, height] = cx.global::<twilight_ui::audit::NativeUiAudit>().elements[id][0];
        anyhow::ensure!(width == 42. && height == 30. && y == 0., "caption geometry differs");
        let position = gpui::point(px(x + width / 2.), px(y + height / 2.));
        window.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position, ..Default::default() }), cx);
        window.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent { position, button: gpui::MouseButton::Left, click_count: 1, ..Default::default() }), cx);
        window.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent { position, button: gpui::MouseButton::Left, click_count: 1, ..Default::default() }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    take_caption(h, cx)
}
fn resize_hidden(raw: usize, width: i32, height: i32) -> anyhow::Result<()> {
    use windows::Win32::{
        Foundation::{HWND, RECT},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    };
    let hwnd = HWND(raw as *mut _);
    let (mut client, mut outer) = (RECT::default(), RECT::default());
    unsafe {
        let previous = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd));
        let result = (|| {
            GetClientRect(hwnd, &mut client)?;
            GetWindowRect(hwnd, &mut outer)?;
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                width + outer.right - outer.left - client.right + client.left,
                height + outer.bottom - outer.top - client.bottom + client.top,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
            )?;
            Ok::<_, anyhow::Error>(())
        })();
        SetThreadDpiAwarenessContext(previous);
        result
    }
}

fn snap(h: H, name: &str, out: &std::path::Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.simulate_next_frame(cx);
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    h.update(cx,|app,w,cx|{
        hidden(w)?;let rt=app.runtime.as_ref().unwrap();let p=rt.app().playback().snapshot();
        let view=app.rhine.view.as_ref().map(|v|v.read(cx));
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({"hidden":true,"active":app.rhine.active,"albumCount":view.map(|v|v.albums.len()),"selected":view.and_then(|v|v.selected_album().map(|a|&a.id)),"mode":view.map(|v|format!("{:?}",v.mode)),"clock":p.clock,"entry":p.window.and_then(|w|w.current).map(|e|e.entry_id),"audit":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
async fn settled(
    h: H,
    cx: &mut AsyncApp,
    predicate: impl Fn(&TwilightDesktopApp, &App) -> bool,
) -> anyhow::Result<()> {
    for _ in 0..100 {
        frame(h, cx).await?;
        if h.update(cx, |a, _, cx| predicate(a, cx))? {
            return Ok(());
        }
    }
    anyhow::bail!("Rhine runtime did not reach expected state")
}
pub fn run(package: PathBuf, out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir(&out)?;
    let profile = out.join("profile");
    fs::create_dir(&profile)?;
    let upgraded_package = out.join("upgrade-fixture");
    copy_package(&package, &upgraded_package)?;
    let mut manifest: Value = serde_json::from_str(&fs::read_to_string(upgraded_package.join("plugin.json"))?)?;
    manifest["version"] = "0.2.10".into();
    fs::write(upgraded_package.join("plugin.json"), serde_json::to_vec_pretty(&manifest)?)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        std::env::set_var("TWILIGHT_GPUI_RHINE_AUDIO_PROBE", "1");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = super::builtins_probe::init(&profile, ThemeMode::Light, false, &io)?;
    io.block_on(rt.plugin_manager().install_dev_directory(&package, true))?;
    rt.app().update_settings(|s| {
        s.startup_experience = Some(twilight_core::settings::StartupExperienceSelection {
            plugin_id: PLUGIN_ID.into(),
            experience_id: twilight_core::hub::rhine::EXPERIENCE_ID.into(),
        })
    })?;
    let descriptor = io.block_on(
        rt.authorize_rhine(twilight_core::twilight_plugins::TwilightPluginPermission::Settings),
    )?;
    let dir = descriptor.paths.data_dir;
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("experience-preferences.json"),json!({"future":42,"localPreferences":{"rhine-music-preferences":json!({"reduced":true,"useDefaultCovers":true,"sound":false,"bgm":false}).to_string()}}).to_string())?;
    fs::write(
        profile.join("music/a1.lrc"),
        "[00:00.00]One real lyric\n[00:05.00]SQLite and the shared player\n[00:10.00]Return to the same album",
    )?;
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    let shutdown = rt.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move|cx|{let outcome=async {
            let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.),px(0.)),size(px(1440.),px(960.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
            let hwnd=cx.update_window(h.into(),|_,w,_|crate::capture::extract_window_hwnd(w).unwrap().0 as usize)?;
            resize_hidden(hwnd,1440,960)?;
            cx.update_window(h.into(),|_,w,cx|{hidden(w)?;w.bounds_changed(cx);anyhow::ensure!(w.viewport_size()==size(px(1440.),px(960.)),"runtime viewport differs");Ok::<_,anyhow::Error>(())})??;
            frame(h,cx).await?;
            settled(h,cx,|a,cx|a.rhine.view.as_ref().is_some_and(|v|v.read(cx).ready)).await?;
            for _ in 0..6 {frame(h,cx).await?}snap(h,"library",&out,cx)?;
            let mut caption_commands = Vec::new();
            for (id, expected) in [("rhine-host-minimize",rhine_window::Command::Minimize),("rhine-host-maximize",rhine_window::Command::Maximize),("rhine-host-close",rhine_window::Command::Close)] {
                let observed = caption_click(h,id,cx)?;
                anyhow::ensure!(observed == expected);
                caption_commands.push(format!("{observed:?}"));
            }
            super::lyrics_settings_probe::click(h,"rhine-tone-Night",cx)?;
            frame(h,cx).await?;snap(h,"host-chrome-night",&out,cx)?;
            super::lyrics_settings_probe::click(h,"rhine-tone-Day",cx)?;
            frame(h,cx).await?;
            let (services,queue,q)=h.update(cx,|a,_,_|(a.rhine.services.clone(),a.rhine.queue.clone(),a.event_queue.clone()))?;
            let copy=rt.clone();
            let verified=cx.update(|cx|gpui_tokio::Tokio::spawn(cx,async move {
                use twilight_core::twilight_db::queue::QueueInsertItem;
                let first=rhine_controller::request(&copy,services.clone(),queue.clone(),"music.library",json!({"revision":-1,"limit":1}),&q).await?;
                if first["albums"].as_array().map(Vec::len)!=Some(1){return Err("过期曲库缓存没有取得新页".into())}
                for (method,params) in [("music.library",json!({"limit":101})),("music.library",json!({"offset":-1})),("library.list",json!({"limit":501})),("library.list",json!({"offset":10_000_001}))] {
                    if rhine_controller::request(&copy,services.clone(),queue.clone(),method,params,&q).await.is_ok(){return Err("越界曲库分页未被拒绝".into())}
                }
                for (method,params) in [("player.mode",json!({"value":null})),("player.mode",json!({"value":2})),("player.sleep",json!({})),("player.sleep",json!({"mode":"minutes","minutes":0})),("player.sleep",json!({"mode":"minutes","minutes":721})),("player.seek",json!({"value":1e12}))] {
                    let state=copy.app().playback().snapshot();
                    if rhine_controller::request(&copy,services.clone(),queue.clone(),method,params,&q).await.is_ok(){return Err("无效播放器参数未被拒绝".into())}
                    let after=copy.app().playback().snapshot();
                    if state.play_mode!=after.play_mode || state.sleep_timer!=after.sleep_timer || state.clock.position!=after.clock.position {return Err("无效播放器参数改变了状态".into())}
                }
                let unchanged=rhine_controller::request(&copy,services.clone(),queue.clone(),"music.library",json!({"revision":first["revision"]}),&q).await?;
                if unchanged["unchanged"]!=true{return Err("相同曲库版本没有复用缓存".into())}
                let list=rhine_controller::request(&copy,services.clone(),queue.clone(),"library.list",json!({"limit":500}),&q).await?;
                if list["total"]!=first["total"]||list["albums"][0]["id"]!=first["albums"][0]["id"]{return Err("宿主专辑列表身份与音乐库不一致".into())}
                let search=rhine_controller::request(&copy,services.clone(),queue.clone(),"library.search",json!({"query":"Daybreak"}),&q).await?;
                let found=search["tracks"].as_array().and_then(|a|a.iter().find(|t|t["id"]=="a1")).ok_or("宿主搜索漏掉当前曲目")?;
                if found.get("filePath").is_some()||found.get("sourcePayloadJson").is_some(){return Err("宿主搜索暴露内部曲目数据".into())}
                let detailed=rhine_controller::request(&copy,services.clone(),queue.clone(),"library.album",json!({"id":found["albumId"]}),&q).await?;
                if !detailed["tracks"].as_array().is_some_and(|a|a.iter().any(|t|t["id"]=="a1")){return Err("搜索不能回到曲目所属专辑".into())}
                let original_like=found["favorite"].as_bool().ok_or("搜索缺少收藏状态")?;
                let liked=rhine_controller::request(&copy,services.clone(),queue.clone(),"library.favorite",json!({"id":"a1"}),&q).await?;
                if liked["favorite"]!=!original_like||liked.get("portablePath").is_some()||liked.get("filePath").is_some(){return Err("收藏投影或状态不符".into())}
                let restored=rhine_controller::request(&copy,services.clone(),queue.clone(),"library.favorite",json!({"id":"a1"}),&q).await?;
                if restored["favorite"]!=original_like{return Err("取消收藏未恢复状态".into())}
                let playlist=rhine_controller::request(&copy,services.clone(),queue.clone(),"library.createPlaylist",json!({"name":"Rhine runtime local"}),&q).await?;
                rhine_controller::request(&copy,services.clone(),queue.clone(),"library.addToPlaylist",json!({"playlistId":playlist,"id":"a1"}),&q).await?;
                let playlists=rhine_controller::request(&copy,services.clone(),queue.clone(),"library.playlists",json!({}),&q).await?;
                let owned=playlists.as_array().unwrap().iter().find(|p|p["id"]==playlist).ok_or("本地歌单未创建")?;
                if owned["tracks"][0]["id"]!="a1"||owned["tracks"][0]["albumId"]!=detailed["id"]{return Err("本地歌单成员或专辑身份不符".into())}
                rhine_controller::request(&copy,services.clone(),queue.clone(),"library.removeFromPlaylist",json!({"playlistId":playlist,"id":"a1"}),&q).await?;
                rhine_controller::request(&copy,services.clone(),queue.clone(),"library.deletePlaylist",json!({"id":playlist}),&q).await?;
                let old_roots=copy.app().settings().snapshot().library_folders;
                for roots in [json!([17]),json!(["x".repeat(4097)]),json!(vec!["root";101])] {
                    if rhine_controller::request(&copy,services.clone(),queue.clone(),"music.scan",json!({"roots":roots}),&q).await.is_ok(){return Err("无效扫描目录被接受".into())}
                    if copy.app().settings().snapshot().library_folders!=old_roots{return Err("无效扫描目录修改了设置".into())}
                }
                let before=copy.app().playback().snapshot().window.unwrap().queue;
                for invalid in [json!({}),json!({"id":"a1","ids":["a1",17]}),json!({"id":"a1","ids":["a1","missing"]}),json!({"id":"a1","ids":["a2"]}),json!({"id":"missing","ids":["a1"]}),json!({"id":"a1","albumId":"missing"})] {
                    if rhine_controller::request(&copy,services.clone(),queue.clone(),"player.play",invalid,&q).await.is_ok(){return Err("无效播放请求被接受".into())}
                    if copy.app().playback().snapshot().window.unwrap().queue!=before{return Err("无效播放请求修改了队列".into())}
                }
                rhine_controller::request(&copy,services.clone(),queue.clone(),"player.play",json!({"id":"a1","ids":["a1","a2","a1"]}),&q).await?;
                let selected=copy.app().playback().snapshot().window.unwrap();
                if selected.queue.index!=0 || selected.queue.total!=3{return Err("重复曲目未选择首个匹配项".into())}
                let catalog=copy.rhine_library_page(0,100,None).await.map_err(|e|e.to_string())?;
                let album=catalog.albums.into_iter().find(|a|a.tracks.iter().any(|t|t.id=="a1")).ok_or("专辑夹具丢失")?;
                rhine_controller::request(&copy,services.clone(),queue.clone(),"player.play",json!({"id":"a1","albumId":album.id}),&q).await?;
                let actual=rhine_controller::request(&copy,services.clone(),queue.clone(),"player.queue",json!({}),&q).await?;
                if actual.as_array().unwrap().iter().map(|t|t["id"].as_str().unwrap()).collect::<Vec<_>>()!=album.tracks.iter().map(|t|t.id.as_str()).collect::<Vec<_>>(){return Err("按专辑播放没有保留完整成员顺序".into())}
                let items=(0..1205).map(|_|QueueInsertItem{track_id:"a1".into(),snapshot_json:None}).collect::<Vec<_>>();
                copy.app().playback().load_tracks(&items,0,twilight_core::PlaybackOrderMode::Sequential,"rhine-queue-probe",false).map_err(|e|e.to_string())?;
                let rows=rhine_controller::request(&copy,services.clone(),queue.clone(),"player.queue",json!({}),&q).await?;
                if rows.as_array().map(Vec::len)!=Some(1205){return Err("队列读取被截断".into())}
                let original_queue=copy.app().playback().snapshot().window.unwrap().queue;
                for (method,params) in [("player.removeQueue",json!({"index":-1})),("player.removeQueue",json!({"index":1205})),("player.reorderQueue",json!({"from":-1,"to":0})),("player.reorderQueue",json!({"from":0,"to":1205}))] {
                    if rhine_controller::request(&copy,services.clone(),queue.clone(),method,params,&q).await.is_ok(){return Err("越界队列操作未被拒绝".into())}
                    if copy.app().playback().snapshot().window.unwrap().queue!=original_queue{return Err("越界操作改变了队列".into())}
                }
                if rows[0]["albumId"]!=detailed["id"]{return Err("队列曲目专辑身份与搜索不一致".into())}
                let first=rows[0]["queueEntryId"].clone();
                rhine_controller::request(&copy,services.clone(),queue.clone(),"player.reorderQueue",json!({"from":0,"to":1204}),&q).await?;
                if rhine_controller::request(&copy,services.clone(),queue.clone(),"player.removeQueue",json!({"index":0}),&q).await.is_ok(){return Err("过期队列未被拒绝".into())}
                let rows=rhine_controller::request(&copy,services.clone(),queue.clone(),"player.queue",json!({}),&q).await?;
                if rows[1204]["queueEntryId"]!=first{return Err("重复曲目重排丢失 occurrence".into())}
                rhine_controller::request(&copy,services.clone(),queue.clone(),"player.removeQueue",json!({"entryId":first}),&q).await?;
                let rows=rhine_controller::request(&copy,services,queue,"player.queue",json!({}),&q).await?;
                if rows.as_array().map(Vec::len)!=Some(1204){return Err("队列删除数量不符".into())}
                Ok::<_,String>(json!({"total":1205,"afterRemove":1204,"duplicateOccurrencesPreserved":true,"staleRejected":true,"invalidPlayPreservesQueue":true,"duplicatePlaySelectsFirst":true,"albumPlaybackOrder":true,"cachedLibraryRevision":true,"searchToAlbum":true,"invalidScanPreservesSettings":true,"invalidQueueBoundsPreserveQueue":true,"invalidLibraryBoundsRejected":true,"invalidPlayerArgumentsPreserveState":true}))
            })).await?.map_err(anyhow::Error::msg)?;
            fs::write(out.join("queue-contract.json"),serde_json::to_vec_pretty(&verified)?)?;
            let local=twilight_core::twilight_db::library::get_track_by_id(rt.app().db(),"a1")?.unwrap();
            let collision=twilight_core::twilight_db::queue::QueueInsertItem{track_id:"a1".into(),snapshot_json:Some(json!({"id":"a1","source":"fixture","title":"Different provider recording","artist":"Another artist","album":"Glass Hours","albumId":"external-edition","duration":183.,"format":"WAV","filePath":local.portable_path,"playlistSourceSnapshot":true}).to_string())};
            rt.app().playback().load_tracks(&[collision],0,twilight_core::PlaybackOrderMode::Sequential,"collision-fixture",false)?;
            settled(h,cx,|a,cx|a.rhine.view.as_ref().is_some_and(|v|v.read(cx).playback.current.as_ref().is_some_and(|t|t.source=="fixture"&&t.title=="Different provider recording"&&t.album_id=="external-edition"))).await?;
            let (album_id,track_id)=h.update(cx,|a,_,cx|{let p=a.rhine.view.as_ref().unwrap().read(cx);let album=p.albums.iter().find(|a|a.tracks.iter().any(|t|t.id=="a1")).unwrap();(album.id.clone(),"a1".to_owned())})?;
            h.update(cx,|a,_,cx|a.native_rhine_action(A::PlayAlbum{album_id:album_id.clone(),track_id:track_id.clone()},cx))?;
            settled(h,cx,|a,_|a.runtime.as_ref().unwrap().app().playback().snapshot().clock.state==twilight_core::PlaybackTransportState::Playing).await?;
            let occurrence=rt.app().playback().snapshot().window.unwrap().current.unwrap().entry_id;
            let prior=rt.app().playback().current_favorite()?;
            h.update(cx,|a,_,cx|a.native_rhine_action(A::ToggleFavorite{track_id:"a1".into()},cx))?;
            settled(h,cx,|a,cx|a.rhine.view.as_ref().and_then(|v|v.read(cx).playback.current.as_ref()).is_some_and(|t|t.favorite!=prior)).await?;
            anyhow::ensure!(rt.app().playback().current_favorite()?!=prior,"Rhine and main player favorites differ");
            let copy=rt.clone();let expected=occurrence.clone();
            cx.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{copy.toggle_playing_favorite(expected).await})).await??;
            settled(h,cx,|a,cx|a.rhine.view.as_ref().and_then(|v|v.read(cx).playback.current.as_ref()).is_some_and(|t|t.favorite==prior)).await?;
            h.update(cx,|a,_,cx|a.native_rhine_action(A::Pause,cx))?;
            settled(h,cx,|a,_|a.runtime.as_ref().unwrap().app().playback().snapshot().clock.state==twilight_core::PlaybackTransportState::Paused).await?;
            h.update(cx,|a,_,cx|a.native_rhine_action(A::Seek{occurrence:occurrence.clone(),seconds:12.},cx))?;
            settled(h,cx,|a,_|(a.runtime.as_ref().unwrap().app().playback().snapshot().clock.position-12.).abs()<1.).await?;
            super::lyrics_settings_probe::click(h,"rhine-open-album",cx)?;
            settled(h,cx,|a,cx|a.rhine.view.as_ref().is_some_and(|v|v.read(cx).mode==ReadingMode::Album)).await?;
            snap(h,"detail",&out,cx)?;
            super::lyrics_settings_probe::click(h,"rhine-open-lyrics",cx)?;
            settled(h,cx,|a,cx|a.rhine.view.as_ref().is_some_and(|v|v.read(cx).mode==ReadingMode::Lyrics)).await?;
            for _ in 0..6 {frame(h,cx).await?}snap(h,"lyrics",&out,cx)?;
            key(h,"escape",cx)?;frame(h,cx).await?;
            console::run(h, &out, cx).await?;
            let back = caption_click(h,"rhine-host-back",cx)?;
            anyhow::ensure!(back == rhine_window::Command::Back);
            key(h,"enter",cx)?;
            anyhow::ensure!(take_caption(h,cx)? == rhine_window::Command::Back, "caption Enter lost focus or dispatched twice");
            h.update(cx,|app,w,cx|app.dispatch_app_event(AppEvent::RhineWindow(back),w,cx))?;
            settled(h,cx,|a,_|!a.rhine.active).await?;
            anyhow::ensure!(rt.app().playback().snapshot().window.unwrap().current.unwrap().entry_id==occurrence);
            h.update(cx,|a,_,cx|a.open_native_rhine(cx))?;
            settled(h,cx,|a,cx|a.rhine.view.as_ref().is_some_and(|v|v.read(cx).ready)).await?;
            h.update(cx,|a,_,cx|{let mut p=a.rhine.view.as_ref().unwrap().read(cx).preferences.clone();p.motion_speed=1.25;a.native_rhine_action(A::SavePreferences(p.clone()),cx);p.motion_speed=1.5;a.native_rhine_action(A::SavePreferences(p),cx);a.native_rhine_action(A::ExitExperience,cx)})?;
            frame(h,cx).await?;snap(h,"returned",&out,cx)?;
            anyhow::ensure!(rt.app().playback().snapshot().window.unwrap().current.unwrap().entry_id==occurrence,"exit replaced transport");
            h.update(cx,|a,_,cx|a.open_native_rhine(cx))?;settled(h,cx,|a,cx|a.rhine.view.as_ref().is_some_and(|v|v.read(cx).ready)).await?;
            let old_services = h.update(cx,|a,_,_|a.rhine.services.clone())?;
            let before_upgrade = rt.app().playback().snapshot();
            let copy=rt.clone();
            cx.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{copy.plugin_manager().install_dev_directory(&upgraded_package,true).await})).await??;
            settled(h,cx,|a,cx|a.rhine.package.as_ref().is_some_and(|p|p.0=="0.2.10")&&a.rhine.view.as_ref().is_some_and(|v|v.read(cx).ready)).await?;
            anyhow::ensure!(h.update(cx,|a,_,cx|!Arc::ptr_eq(&a.rhine.services,&old_services)&&a.rhine.view.as_ref().unwrap().read(cx).preferences.motion_speed==1.5)?,"upgrade kept an old session or lost preferences");
            anyhow::ensure!(rt.app().playback().snapshot().window.unwrap().current.unwrap().entry_id==occurrence);
            let after_upgrade = rt.app().playback().snapshot();
            anyhow::ensure!(after_upgrade.clock.state==before_upgrade.clock.state && (after_upgrade.clock.position-before_upgrade.clock.position).abs()<0.01 && after_upgrade.window.as_ref().unwrap().queue==before_upgrade.window.as_ref().unwrap().queue,"upgrade changed the shared transport");
            snap(h,"upgrade-reopened",&out,cx)?;
            anyhow::ensure!(h.update(cx,|a,_,cx|a.rhine.view.as_ref().unwrap().read(cx).preferences.motion_speed)?==1.5);
            let saved:Value=serde_json::from_str(&fs::read_to_string(dir.join("experience-preferences.json"))?)?;anyhow::ensure!(saved["future"]==42);
            h.update(cx,|a,_,cx|a.native_rhine_action(A::Host{method:"host.exit".into(),params:json!({}),request:0},cx))?;
            settled(h,cx,|a,_|!a.rhine.active).await?;
            h.update(cx,|a,_,cx|a.open_native_rhine(cx))?;settled(h,cx,|a,cx|a.rhine.view.as_ref().is_some_and(|v|v.read(cx).ready)).await?;
            let empty=profile.join("scan-empty");fs::create_dir(&empty)?;
            let (services,queue,q)=h.update(cx,|a,_,_|(a.rhine.services.clone(),a.rhine.queue.clone(),a.event_queue.clone()))?;
            let copy=rt.clone();let root=empty.to_string_lossy().into_owned();
            cx.update(|cx|gpui_tokio::Tokio::spawn(cx,async move {rhine_controller::request(&copy,services,queue,"music.scan",json!({"roots":[root,root]}),&q).await})).await?.map_err(anyhow::Error::msg)?;
            settled(h,cx,|a,_|!a.runtime.as_ref().unwrap().app().scan_service().snapshot().state.is_active()).await?;
            let normalized=twilight_core::twilight_db::identity::normalize_portable_library_path(&empty.to_string_lossy());
            anyhow::ensure!(rt.app().settings().snapshot().library_folders==vec![normalized.clone()]);
            let scan=rt.app().scan_service().snapshot();anyhow::ensure!(scan.roots==vec![PathBuf::from(normalized)]&&scan.error.is_none());
            let copy=rt.clone();cx.update(|cx|gpui_tokio::Tokio::spawn(cx,async move{copy.set_plugin_enabled_and_sync(PLUGIN_ID,false).await})).await??;
            settled(h,cx,|a,_|!a.rhine.active).await?;snap(h,"disabled-return",&out,cx)?;
            anyhow::ensure!(rt.app().playback().snapshot().window.unwrap().current.unwrap().entry_id==occurrence);
            anyhow::ensure!(h.update(cx,|a,_,_|a.notice_store.active.iter().all(|n|!n.message.contains("插件当前已停用")))?,"ordinary disable surfaced a retry error");
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"installed":PLUGIN_ID,"startupRestored":true,"playPauseSeek":true,"favoriteBidirectional":true,"captionCommandsReadBack":caption_commands,"captionBackAndEnter":true,"upgradeReplacesSessionPreservesPlayback":true,"crossProviderIdCollisionRetained":true,"exitRetainsQueueOccurrence":true,"hostExitReturns":true,"scanRootsPersisted":true,"scan":scan,"disableReturnsToShell":true,"disableWithoutErrorToast":true,"preferencesReopened":true,"queue":verified,"backend":"bridge-pcm","occurrence":occurrence,"profile":profile}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;*done.lock().unwrap()=Some(outcome);cx.update(|cx|cx.quit());}).detach();
    });
    io.block_on(shutdown.shutdown_async())?;
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("missing Rhine probe result"))?
}
