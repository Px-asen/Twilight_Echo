//! Whole-queue saves use actual controls and production DB results, including late replies.
use super::*;
use serde_json::Value;
use twilight_ui::overlays::ToastKind;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindowVisible};

async fn paint(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..5 {
        cx.update_window(h.into(), |_, w, cx| {
            let hwnd = crate::capture::extract_window_hwnd(w).unwrap();
            anyhow::ensure!(
                w.is_visible()
                    && unsafe { IsWindowVisible(hwnd) }.as_bool()
                    && unsafe { GetForegroundWindow() } != hwnd
            );
            w.refresh();
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(Duration::from_millis(35))
            .await;
    }
    Ok(())
}
async fn click(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    super::super::drawer_motion_probe::click(h, id, cx)?;
    paint(h, cx).await
}
fn key(h: H, name: &'static str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let stroke = gpui::Keystroke::parse(name)?;
        w.dispatch_keystroke(stroke.clone(), cx);
        w.dispatch_event(
            PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn name(h: H, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, "dlg-text-input", cx).await?;
    key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        let mut stroke = gpui::Keystroke::parse("a").unwrap();
        stroke.key_char = Some(value.into());
        w.dispatch_keystroke(stroke, cx);
    })?;
    paint(h, cx).await?;
    let actual = h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.playlist_name_input.clone()
    })?;
    anyhow::ensure!(
        actual == value,
        "queue save input lost typed text: expected {value:?}, actual {actual:?}"
    );
    Ok(())
}
async fn opened(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    if !h.update(cx, |v, _, cx| v.shell.read(cx).model.queue.open)? {
        click(h, "pb-queue", cx).await?;
    }
    click(h, "q-save-btn", cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v.dialogs_host.read(cx).model.active_dialog
            == Some(DialogKind::QueueSavePlaylist))?
    );
    Ok(())
}
async fn saved(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..50 {
        paint(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            v.dialogs_host.read(cx).model.active_dialog.is_none()
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("queue save did not close")
}
fn shot(h: H, out: &Path, label: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx,|v,w,cx|{
        let m=&v.dialogs_host.read(cx).model;
        let rt=v.runtime.as_ref().unwrap();
        let playlists=personal::list_playlists(rt.app().db())?.into_iter().map(|p|Ok(json!({"id":p.id,"name":p.name,"members":personal::get_playlist_items(rt.app().db(),&p.id)?}))).collect::<anyhow::Result<Vec<_>>>()?;
        let value=json!({"dialog":m.active_dialog,"name":m.playlist_name_input,"pending":m.queue_save_pending,"error":m.queue_save_error,"epoch":v.queue_save_epoch,"queue":rows(rt)?,"playlists":playlists,"history":v.notice_store.history().iter().map(|n|json!({"kind":format!("{:?}",n.kind),"message":n.message})).collect::<Vec<_>>(),"floating":v.notice_store.active.len(),"center":m.task_center_open,"paused":rt.app().playback().snapshot().clock.state==PlaybackTransportState::Paused,"visible":w.is_visible(),"foreground":unsafe{GetForegroundWindow()}==crate::capture::extract_window_hwnd(w).unwrap()});
        w.render_to_image()?.save(out.join(format!("{label}.png")))?;fs::write(out.join(format!("{label}.json")),serde_json::to_vec_pretty(&value)?)?;Ok(value)
    })?
}
async fn delayed_result(h: H, out: &Path, fail: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    opened(h, cx).await?;
    name(h, if fail { "Rejected A" } else { "Saved A" }, cx).await?;
    // Hold delivery, not the database or UI thread. The reply is the real save
    // task's result; replay it after the user has opened a new dialog.
    let intercepted: SharedEventQueue = Arc::new(Mutex::new(Vec::new()));
    let old = h.update(cx, |v, _, _| {
        std::mem::replace(&mut v.event_queue, intercepted.clone())
    })?;
    let submitted = async {
        key(h, "enter", cx)?;
        paint(h, cx).await
    }
    .await;
    h.update(cx, |v, _, _| v.event_queue = old.clone())?;
    submitted?;
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.queue_save_pending
    })?);
    let mut reply = None;
    for _ in 0..60 {
        reply = {
            let mut events = intercepted.lock().unwrap();
            events
                .iter()
                .position(|e| matches!(e, AppEvent::QueuePlaylistSaved { .. }))
                .map(|index| events.remove(index))
        };
        if reply.is_some() {
            break;
        }
        paint(h, cx).await?;
    }
    let reply = reply.ok_or_else(|| anyhow::anyhow!("save result did not arrive"))?;
    old.lock()
        .unwrap()
        .extend(intercepted.lock().unwrap().drain(..));
    match &reply {
        AppEvent::QueuePlaylistSaved { result, .. } => anyhow::ensure!(result.is_err() == fail),
        _ => anyhow::bail!("unexpected delayed event"),
    };
    click(h, "dlg-cancel", cx).await?;
    opened(h, cx).await?;
    name(h, "New dialog B", cx).await?;
    let before = h.update(cx, |v, _, _| v.notice_store.history().len())?;
    h.update(cx, |v, w, cx| v.dispatch_app_event(reply, w, cx))?;
    paint(h, cx).await?;
    let state = shot(h, out, if fail { "late-error" } else { "late-success" }, cx)?;
    anyhow::ensure!(
        state["dialog"] == "queueSavePlaylist"
            && state["name"] == "New dialog B"
            && state["pending"] == false
            && state["error"] == ""
    );
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.notice_store.history().len())? == before,
        "closed request announced success"
    );
    click(h, "dlg-cancel", cx).await?;
    Ok(())
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    h.update(cx, |_, w, _| {
        crate::capture::present_motion_fixture(w, 1264., 727.)
    })??;
    super::super::navigation_motion_probe::resize(h, 1264., 727., cx).await?;
    paint(h, cx).await?;
    let chosen = rows(rt)?[1].entry_id.clone();
    click(h, &format!("q-append-{chosen}"), cx).await?;
    anyhow::ensure!(rows(rt)?.len() == 13);
    opened(h, cx).await?;
    name(h, "Retry playlist", cx).await?;
    shot(h, out, "same-name-draft", cx)?;
    key(h, "enter", cx)?;
    saved(h, cx).await?;
    super::notice(h, ToastKind::Success, "已将队列存为歌单", cx)?;
    let target = personal::list_playlists(rt.app().db())?
        .into_iter()
        .find(|p| p.name == "Retry playlist")
        .unwrap();
    let ids: Vec<_> = personal::get_playlist_items(rt.app().db(), &target.id)?
        .into_iter()
        .map(|p| p.track_id)
        .collect();
    anyhow::ensure!(ids.len() == 12 && ids[0] == "a2" && rows(rt)?.len() == 13);
    opened(h, cx).await?;
    name(h, "Retry playlist", cx).await?;
    key(h, "enter", cx)?;
    saved(h, cx).await?;
    anyhow::ensure!(personal::get_playlist_items(rt.app().db(), &target.id)?.len() == 12);
    anyhow::ensure!(
        personal::list_playlists(rt.app().db())?
            .iter()
            .filter(|p| p.name == "Retry playlist")
            .count()
            == 1
    );
    click(h, "tb-notifications", cx).await?;
    shot(h, out, "saved-center", cx)?;
    click(h, "tb-notifications", cx).await?;
    delayed_result(h, out, false, cx).await?;
    rt.app().db().write(|tx|{tx.execute_batch("CREATE TRIGGER queue_save_fail BEFORE INSERT ON playlist_items BEGIN SELECT RAISE(ABORT,'delayed save failure'); END")?;Ok(())})?;
    delayed_result(h, out, true, cx).await?;
    rt.app().db().write(|tx| {
        tx.execute_batch("DROP TRIGGER queue_save_fail")?;
        Ok(())
    })?;
    opened(h, cx).await?;
    name(h, "New dialog B", cx).await?;
    key(h, "enter", cx)?;
    saved(h, cx).await?;
    let final_state = shot(h, out, "final", cx)?;
    anyhow::ensure!(final_state["paused"] == true);
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(
            &json!({"sameNameAppended":true,"savedDeduplicated":true,"queueOccurrencesPreserved":true,"secondSaveKeptId":true,"centerNotice":true,"lateSuccessIgnored":true,"lateErrorIgnored":true,"newDialogSaved":true,"paused":true,"visible":true,"foreground":false}),
        )?,
    )?;
    Ok(())
}
