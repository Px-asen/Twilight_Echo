//! Real hidden production queue controls, native input and persisted membership receipts.
use super::live_route_probe::press;
use super::lyrics_settings_probe::{frame, hidden, key};
use super::*;
use gpui::{AsyncApp, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
use serde_json::json;
use std::path::Path;
use twilight_core::twilight_db::{library, personal, queue};
type H = WindowHandle<TwilightDesktopApp>;
#[path="queue_workspace_probe.rs"] mod workspace_probe;
#[path="queue_playlist_motion_probe.rs"] mod playlist_motion;
#[path="queue_save_probe.rs"] mod save_probe;
pub use workspace_probe::run_workspace;
fn rows(rt: &TwilightRuntime) -> anyhow::Result<Vec<queue::QueueEntryView>> {
    let q = rt
        .app()
        .playback()
        .snapshot()
        .window
        .ok_or_else(|| anyhow::anyhow!("missing queue"))?
        .queue;
    Ok(queue::read_queue_page(rt.app().db(), &q.id, 0, 100)?.items)
}
async fn ready(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..45 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            !v.shell.read(cx).model.queue.busy
                && v.dialogs_host
                    .read(cx)
                    .model
                    .queue_add_to_playlist
                    .busy_target
                    .is_none()
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("queue action did not settle")
}
fn shot(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{
        hidden(w)?;w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        let rt=v.runtime.as_ref().unwrap();let state=rt.app().playback().snapshot();
        let playlists=personal::list_playlists(rt.app().db())?.into_iter().map(|p|Ok(json!({"name":p.name,"items":personal::get_playlist_items(rt.app().db(),&p.id)?}))).collect::<anyhow::Result<Vec<_>>>()?;
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({"hidden":true,"playing":state.clock.state==PlaybackTransportState::Playing,"queue":state.window.as_ref().map(|w|&w.queue),"rows":rows(rt)?,"picker":v.dialogs_host.read(cx).model.queue_add_to_playlist,"playlists":playlists,"notices":v.notice_store.history().iter().map(|n|json!({"kind":format!("{:?}",n.kind),"message":n.message.to_string()})).collect::<Vec<_>>(),"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
fn notice(h: H, kind: twilight_ui::overlays::ToastKind, message: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    anyhow::ensure!(h.update(cx, |v, _, _| v.notice_store.history().iter().any(|n|n.kind==kind && n.message==message))?, "missing {kind:?} notice: {message}");
    anyhow::ensure!(h.update(cx, |v, _, _| v.notice_store.active.iter().all(|n|n.message.as_ref()!=message))?, "center-only notice displayed as toast: {message}");
    Ok(())
}
fn center(cx: &mut AsyncApp, id: &str) -> anyhow::Result<gpui::Point<gpui::Pixels>> {
    let b = cx
        .update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|v| v.first())
                .copied()
        })
        .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
    Ok(gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.)))
}
fn focused(cx: &mut AsyncApp, id: &str) -> anyhow::Result<()> {
    let (found, observed) = cx.update(|cx| {
        let elements = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        (
            elements.contains_key(id),
            elements
                .keys()
                .filter(|k| k.contains("focused-"))
                .cloned()
                .collect::<Vec<_>>(),
        )
    });
    anyhow::ensure!(found, "expected focused {id}, observed {observed:?}");
    Ok(())
}
async fn hover(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let p = center(cx, id)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
async fn drag(h: H, from: &str, to: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let a = center(cx, from)?;
    let b = center(cx, to)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: a,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: a,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: a + gpui::point(px(5.), px(6.)),
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: b,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: b,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    ready(h, cx).await
}
async fn text(h: H, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    press(h, "queue-pl-new-name", false, cx).await?;
    key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let mut k = gpui::Keystroke::parse("a")?;
        k.key_char = Some(value.into());
        w.dispatch_keystroke(k, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("profile-")
        .tempdir_in(&out)?
        .keep();
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = super::builtins_probe::init(&profile, ThemeMode::Light, false, &io)?;
    rt.app().update_settings(|s| {
        s.player_bar = Some(json!({"mode":"compact","modeSource":"user","visibility":"visible"}))
    })?;
    personal::upsert_playlist(
        rt.app().db(),
        "queue-selection",
        "Queue selection",
        "manual",
        "",
        None,
        false,
        None,
        None,
        &[],
    )?;
    let track = library::get_track_by_id(rt.app().db(), "a2")?
        .ok_or_else(|| anyhow::anyhow!("fixture a2"))?;
    personal::append_tracks_to_manual_playlist(rt.app().db(), None, "Retry playlist", &[track])?;
    let done = Arc::new(Mutex::new(None));
    let ret = done.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()),None,Default::default()).publish(cx);
        cx.spawn(async move|cx|{
            let job=async {
                let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.),px(0.)),size(px(1264.),px(727.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
                ready(h,cx).await?;press(h,"pb-queue",false,cx).await?;
                let initial=rows(&rt)?;let chosen=initial[1].entry_id.clone();let current=initial[0].entry_id.clone();
                if std::env::var_os("TWILIGHT_GPUI_QUEUE_SAVE_PROBE").is_some(){
                    save_probe::run(h,&out,&rt,cx).await?;return Ok::<_,anyhow::Error>(());
                }
                if std::env::var_os("TWILIGHT_GPUI_QUEUE_PLAYLIST_MOTION").is_some(){
                    playlist_motion::run(h,&out,&rt,&chosen,cx).await?;return Ok::<_,anyhow::Error>(());
                }
                hover(h,&format!("q-next-{chosen}"),cx).await?;shot(h,&out,"queue-hover",cx)?;
                press(h,&format!("q-next-{chosen}"),false,cx).await?;ready(h,cx).await?;
                let after_next=rows(&rt)?;anyhow::ensure!(after_next.len()==13&&after_next[1].track_id=="a2"&&after_next[1].entry_id!=chosen,"next did not duplicate chosen occurrence");
                press(h,&format!("q-append-{chosen}"),false,cx).await?;ready(h,cx).await?;
                anyhow::ensure!(rows(&rt)?.len()==14&&rows(&rt)?.last().unwrap().track_id=="a2","tail append");
                shot(h,&out,"before-alt",cx)?;key(h,"alt-up",cx)?;ready(h,cx).await?;shot(h,&out,"after-alt",cx)?;
                anyhow::ensure!(rows(&rt)?[1].entry_id==chosen,"Alt+Up failed");
                drag(h,&format!("q-play-{chosen}"),&format!("q-play-{}",initial[3].entry_id),cx).await?;
                let moved=rows(&rt)?;let position=moved.iter().position(|r|r.entry_id==chosen).unwrap();
                anyhow::ensure!(position==3&&moved[position+1].entry_id==initial[3].entry_id,"drag ordering {:?}",moved.iter().map(|r|&r.track_id).collect::<Vec<_>>());
                anyhow::ensure!(rt.app().playback().snapshot().window.unwrap().queue.selected_entry_id==Some(current));
                anyhow::ensure!(rt.app().playback().snapshot().clock.state==PlaybackTransportState::Paused,"row actions started playback");
                hover(h,&format!("q-playlist-{chosen}"),cx).await?;shot(h,&out,"queue-reordered",cx)?;
                press(h,&format!("q-playlist-{chosen}"),false,cx).await?;ready(h,cx).await?;
                let picker=h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.queue_add_to_playlist.clone())?;
                anyhow::ensure!(picker.target_label=="02 · Tide · Mira Chen");
                anyhow::ensure!(picker.local_playlists.iter().any(|p|p.name=="Retry playlist"&&p.contains));
                shot(h,&out,"playlist-picker",cx)?;
                focused(cx,"queue-pl-focused-queue-pl-start-create-local")?;
                for _ in 0..3 {key(h,"tab",cx)?;frame(h,cx).await?;}
                focused(cx,"queue-pl-focused-queue-pl-close")?;
                key(h,"tab",cx)?;frame(h,cx).await?;
                focused(cx,"queue-pl-focused-queue-pl-start-create-local")?;
                key(h,"escape",cx)?;ready(h,cx).await?;
                focused(cx,&format!("q-focused-playlist-{chosen}"))?;
                press(h,&format!("q-playlist-{chosen}"),false,cx).await?;ready(h,cx).await?;
                let index=picker.local_playlists.iter().position(|p|p.name=="Queue selection").unwrap();
                press(h,&format!("queue-pl-local-{index}"),false,cx).await?;ready(h,cx).await?;
                anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"queue-selection")?[0].track_id=="a2","added current or same-title different track");
                notice(h,twilight_ui::overlays::ToastKind::Success,"已添加到歌单「Queue selection」",cx)?;shot(h,&out,"playlist-added-notice",cx)?;
                let duplicate_track=library::get_track_by_id(rt.app().db(),"a2")?.unwrap();
                personal::remove_tracks_from_manual_playlist(rt.app().db(),"queue-selection",std::slice::from_ref(&duplicate_track))?;
                press(h,&format!("q-playlist-{chosen}"),false,cx).await?;ready(h,cx).await?;
                anyhow::ensure!(h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.queue_add_to_playlist.local_playlists.iter().any(|p|p.id=="queue-selection"&&!p.contains))?);
                personal::append_tracks_to_manual_playlist(rt.app().db(),Some("queue-selection"),"Queue selection",&[duplicate_track])?;
                press(h,&format!("queue-pl-local-{index}"),false,cx).await?;ready(h,cx).await?;
                notice(h,twilight_ui::overlays::ToastKind::Info,"「02 · Tide」已在歌单「Queue selection」中",cx)?;
                anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"queue-selection")?.len()==1,"duplicate race appended twice");shot(h,&out,"playlist-duplicate-notice",cx)?;
                press(h,&format!("q-playlist-{chosen}"),false,cx).await?;ready(h,cx).await?;shot(h,&out,"playlist-member",cx)?;
                press(h,"queue-pl-start-create-local",false,cx).await?;frame(h,cx).await?;text(h,"Recovered playlist",cx).await?;key(h,"tab",cx)?;frame(h,cx).await?;anyhow::ensure!(personal::list_playlists(rt.app().db())?.iter().all(|p|p.name!="Recovered playlist"),"Tab submitted create form");shot(h,&out,"playlist-create",cx)?;
                rt.app().db().write(|tx|{tx.execute_batch("CREATE TRIGGER queue_probe_failure BEFORE INSERT ON playlist_items BEGIN SELECT RAISE(ABORT,'fixture write failure'); END")?;Ok(())})?;
                press(h,"queue-pl-create-confirm",false,cx).await?;ready(h,cx).await?;
                anyhow::ensure!(h.update(cx,|v,_,cx|!v.dialogs_host.read(cx).model.queue_add_to_playlist.error_message.is_empty())?);shot(h,&out,"playlist-error",cx)?;
                anyhow::ensure!(h.update(cx,|v,_,_|v.notice_store.history().iter().all(|n|n.message!="已创建歌单「Recovered playlist」并添加"))?,"failed create announced success");
                for _ in 0..3 {key(h,"tab",cx)?;frame(h,cx).await?;}
                focused(cx,"queue-pl-focused-queue-pl-close")?;
                let close=center(cx,"queue-pl-close")?;
                let panel=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements["queue-playlist-dialog"][0]);
                anyhow::ensure!(close.y.as_f32()>panel[1]&&close.y.as_f32()<panel[1]+panel[3]-20.,"focused close stayed below scroll viewport");
                shot(h,&out,"playlist-error-bottom",cx)?;
                key(h,"tab",cx)?;frame(h,cx).await?;
                focused(cx,"queue-pl-focused-queue-pl-new-name")?;
                anyhow::ensure!(personal::list_playlists(rt.app().db())?.iter().all(|p|p.name!="Recovered playlist"));
                rt.app().db().write(|tx|{tx.execute_batch("DROP TRIGGER queue_probe_failure")?;Ok(())})?;
                press(h,"queue-pl-create-confirm",false,cx).await?;ready(h,cx).await?;
                let saved=personal::list_playlists(rt.app().db())?.into_iter().find(|p|p.name=="Recovered playlist").unwrap();
                anyhow::ensure!(personal::get_playlist_items(rt.app().db(),&saved.id)?[0].track_id=="a2");shot(h,&out,"playlist-saved",cx)?;
                notice(h,twilight_ui::overlays::ToastKind::Success,"已创建歌单「Recovered playlist」并添加",cx)?;
                press(h,"q-clear-btn",false,cx).await?;ready(h,cx).await?;shot(h,&out,"queue-cleared",cx)?;
                anyhow::ensure!(rows(&rt)?.is_empty(),"clear retained queue entries");
                anyhow::ensure!(h.update(cx,|v,_,cx|!v.shell.read(cx).model.queue.open)?,"cleared queue kept drawer open");
                fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"backend":"bridge-pcm","input":"native pointer/keyboard dispatch","duplicateNext":true,"duplicateTail":true,"altMove":true,"dragMove":true,"capturedTrack":"a2","sameTitleOtherTrack":"a3","membership":true,"failedCreateRolledBack":true,"retrySaved":true,"addedNotice":true,"createdNotice":true,"duplicateRaceNotice":true,"failureDidNotAnnounceSuccess":true,"profile":profile}))?)?;
                Ok::<_,anyhow::Error>(())
            }.await;*done.lock().unwrap()=Some(job);cx.update(|cx|cx.quit());
        }).detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no queue result"))?
}
