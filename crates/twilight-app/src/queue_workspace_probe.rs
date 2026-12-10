//! Full application: enter through the queue drawer. Inputs go to the actual window.
use super::*;
use gpui::{Keystroke, QuitMode, ScrollDelta, ScrollEvent, point};
use serde_json::Value;
use std::time::Duration;
async fn paint(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.background_executor()
        .timer(Duration::from_millis(190))
        .await;
    c.update_window(h.into(), |_, w, cx| {
        let a = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        a.elements.clear();
        a.values.clear();
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(())
}
fn press_key(h: H, key: &'static str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse(key)?, cx);
        w.dispatch_event(
            PlatformInput::KeyUp(gpui::KeyUpEvent {
                keystroke: Keystroke::parse(key)?,
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn tap(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    super::super::drawer_motion_probe::click(h, id, c)?;
    paint(h, c).await
}
async fn edit_name(h: H, name: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    tap(h, "workspace-name", c).await?;
    press_key(h, "ctrl-a", c)?;
    if name.is_empty() {
        press_key(h, "backspace", c)?;
    } else {
        c.update_window(h.into(), |_, w, cx| {
            let mut key = Keystroke::parse("a")?;
            key.key_char = Some(name.into());
            w.dispatch_keystroke(key, cx);
            Ok::<_, anyhow::Error>(())
        })??;
    }
    paint(h, c).await
}
async fn operation_done(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..20 {
        paint(h, c).await?;
        let m = h.update(c, |v, _, cx| v.dialogs_host.read(cx).model.queue_workspace.clone())?;
        if !m.pending && !m.restoring {
            anyhow::ensure!(m.operation_error.is_none(), "workspace operation: {:?}", m.operation_error);
            return Ok(());
        }
    }
    anyhow::bail!("workspace operation did not settle")
}
async fn rejected_enter(
    h: H,
    out: &Path,
    tag: &str,
    rt: &TwilightRuntime,
    c: &mut AsyncApp,
) -> anyhow::Result<()> {
    let request = h.update(c, |v, _, _| v.workspace_request)?;
    let before = rt.app().playback().workspace_snapshot()?;
    press_key(h, "enter", c)?;
    paint(h, c).await?;
    let state = shot_state(h, out, tag, c)?;
    anyhow::ensure!(h.update(c, |v, _, _| v.workspace_request)? == request, "disabled save started a request: {state}");
    anyhow::ensure!(rt.app().playback().workspace_snapshot()? == before, "disabled save changed persisted data");
    anyhow::ensure!(state["operationError"].is_null() && state["pending"] == false && state["saveEnabled"] == false, "disabled save displayed an error: {state}");
    Ok(())
}
async fn wheel(h: H, id: &str, dy: f32, c: &mut AsyncApp) -> anyhow::Result<()> {
    let pos = center(c, id)?;
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: pos,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: pos,
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            }),
            cx,
        );
    })?;
    paint(h, c).await
}
fn shot_state(h: H, out: &Path, key: &str, c: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(c,|v,w,cx|{
        w.render_to_image()?.save(out.join(format!("{key}.png")))?;
        let m=&v.dialogs_host.read(cx).model.queue_workspace;
        let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let r=json!({"history":m.history_tab,"name":m.name,"selected":m.selected,"deleting":m.deleting,"focus":a.values.get("qws-focused"),
            "queueLength":m.total,"pending":m.pending,"operationError":m.operation_error,"restoreResult":m.restore_result,
            "saveEnabled":twilight_pages::queue_workspace::can_save_new_session(m.total,m.busy||m.pending||m.restoring,&m.name),
            "rows":a.values.get("qws-history-range").and_then(|raw|serde_json::from_str::<Value>(raw).ok()),"sessions":m.snapshot.as_ref().map(|s|s.data.sessions.len()),
            "motion":a.values.iter().filter(|(k,_)|k.starts_with("qws-press-")).map(|(k,v)|(k,serde_json::from_str::<Value>(v).unwrap())).collect::<std::collections::BTreeMap<_,_>>(),
            "bounds":a.elements.iter().filter(|(k,_)|k.starts_with("workspace-")||k.starts_with("queue-workspace")).collect::<std::collections::BTreeMap<_,_>>()});
        fs::write(out.join(format!("{key}.json")),serde_json::to_vec_pretty(&r)?)?;Ok::<_,anyhow::Error>(r)
    })?
}
async fn press_feedback(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    c: &mut AsyncApp,
) -> anyhow::Result<()> {
    for (name, preference, tier, seconds) in [
        ("full", twilight_core::MotionPreference::Full, 280, 0.16),
        (
            "reduced",
            twilight_core::MotionPreference::Reduced,
            120,
            0.12,
        ),
        ("off", twilight_core::MotionPreference::Off, 0, 0.),
    ] {
        rt.app()
            .update_settings(|s| s.motion_preference = preference)?;
        h.update(c, |a, _, cx| {
            a.dialogs_host.update(cx, |v, cx| {
                v.motion_tier = tier;
                cx.notify()
            })
        })?;
        paint(h, c).await?;
        let position = center(c, "queue-sessions-tab")?;
        c.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        c.background_executor()
            .timer(Duration::from_millis(30))
            .await;
        c.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        let mid = shot_state(h, out, &format!("press-{name}-mid"), c)?;
        let v = &mid["motion"]["qws-press-queue-sessions-tab"];
        anyhow::ensure!(
            (v["duration"].as_f64().unwrap() - seconds).abs() < 0.00001,
            "motion tier {name}: {v}"
        );
        let opacity = v["opacity"].as_f64().unwrap();
        anyhow::ensure!(
            if tier == 0 {
                (opacity - 0.8).abs() < 0.001
            } else {
                opacity > 0.8 && opacity < 1.
            },
            "press middle {name}: {v}"
        );
        paint(h, c).await?;
        let end = shot_state(h, out, &format!("press-{name}-end"), c)?;
        anyhow::ensure!(
            (end["motion"]["qws-press-queue-sessions-tab"]["opacity"]
                .as_f64()
                .unwrap()
                - 0.8)
                .abs()
                < 0.001
        );
        c.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        })?;
        paint(h, c).await?;
        let release = shot_state(h, out, &format!("press-{name}-release"), c)?;
        anyhow::ensure!(
            release["motion"]["qws-press-queue-sessions-tab"]["opacity"]
                .as_f64()
                .is_some_and(|n| (n - 1.).abs() < 0.001)
        );
    }
    rt.app()
        .update_settings(|s| s.motion_preference = twilight_core::MotionPreference::Full)?;
    h.update(c, |a, _, cx| {
        a.dialogs_host.update(cx, |v, cx| {
            v.motion_tier = 280;
            cx.notify()
        })
    })?;
    Ok(())
}
async fn save_and_tab_contract(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    c: &mut AsyncApp,
) -> anyhow::Result<()> {
    let before = rt.app().playback().workspace_snapshot()?;
    edit_name(h, "晨光清单", c).await?;
    press_key(h, "enter", c)?;
    operation_done(h, c).await?;
    let saved = rt.app().playback().workspace_snapshot()?;
    anyhow::ensure!(saved.data.sessions.len() == before.data.sessions.len() + 1);
    let session = saved.data.sessions.iter().find(|s| s.name == "晨光清单")
        .ok_or_else(|| anyhow::anyhow!("valid Chinese Enter did not save a session"))?;
    shot_state(h, out, "10-chinese-enter-saved", c)?;
    wheel(h, "workspace-sessions-viewport", -2500., c).await?;
    tap(h, &format!("workspace-session-{}", session.id), c).await?;
    for (tag, tab) in [("11-same-tab", "queue-sessions-tab"), ("12-history-tab", "queue-history-tab")] {
        tap(h, "workspace-restore", c).await?;
        operation_done(h, c).await?;
        let restored = shot_state(h, out, &format!("{tag}-restored"), c)?;
        anyhow::ensure!(restored["restoreResult"]["restored"] == 12 && restored["restoreResult"]["unavailable"] == 0, "paused restore failed: {restored}");
        anyhow::ensure!(rt.app().playback().snapshot().clock.state == twilight_core::PlaybackTransportState::Paused, "restore started playback");
        tap(h, tab, c).await?;
        let switched = shot_state(h, out, &format!("{tag}-cleared"), c)?;
        anyhow::ensure!(switched["restoreResult"].is_null() && switched["name"] == "晨光清单" && switched["selected"] == session.id, "tab did not clear only restore feedback: {switched}");
        if tab == "queue-history-tab" {
            tap(h, "queue-sessions-tab", c).await?;
            let returned = shot_state(h, out, "12-sessions-returned", c)?;
            anyhow::ensure!(returned["restoreResult"].is_null() && returned["name"] == "晨光清单" && returned["selected"] == session.id, "return retained restore feedback: {returned}");
        }
    }
    // Remove only the session created above, leaving the existing persistence fixture intact.
    tap(h, "workspace-delete", c).await?;
    tap(h, "workspace-delete-confirm", c).await?;
    operation_done(h, c).await?;
    let deleted = shot_state(h, out, "13-created-session-deleted", c)?;
    anyhow::ensure!(deleted["selected"].is_null() && deleted["deleting"] == false && deleted["sessions"] == 18);
    tap(h, "workspace-name", c).await?;
    press_key(h, "escape", c)?;
    paint(h, c).await?;
    tap(h, "q-clear-btn", c).await?;
    if !h.update(c, |v, _, cx| v.shell.read(cx).model.queue.open)? {
        tap(h, "pb-queue", c).await?;
    }
    tap(h, "q-sessions-btn", c).await?;
    paint(h, c).await?;
    edit_name(h, "空队列试存", c).await?;
    anyhow::ensure!(h.update(c, |v, _, cx| v.dialogs_host.read(cx).model.queue_workspace.total)? == 0, "clear did not empty queue");
    rejected_enter(h, out, "14-empty-queue-enter", rt, c).await?;
    Ok(())
}
pub fn run_workspace(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let restart_profile = std::env::var_os("TWILIGHT_GPUI_QUEUE_RESTART_PROFILE").map(PathBuf::from);
    let restart = restart_profile.is_some();
    let profile = if let Some(profile) = restart_profile {
        anyhow::ensure!(profile.join("data/twilight.sqlite").is_file(), "restart requires the first probe's profile");
        profile
    } else {
        tempfile::Builder::new().prefix("profile-").tempdir_in(&out)?.keep()
    };
    unsafe { std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile) };
    let io = tokio::runtime::Runtime::new()?;
    let rt = super::super::builtins_probe::init(
        &profile,
        if std::env::var_os("TWILIGHT_GPUI_QUEUE_DARK").is_some() {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        restart,
        &io,
    )?;
    if !restart {
        let fixture = std::env::var_os("TWILIGHT_QUEUE_WORKSPACE_FIXTURE")
            .map(PathBuf::from)
            .unwrap_or_else(|| out.parent().unwrap().join("workspace.json"));
        twilight_core::twilight_db::queue_workspace::import_document(
            rt.app().db(),
            "isolated-queue-reading",
            &fs::read_to_string(fixture)?,
            1796086800000,
        )?;
    }
    let ret = Arc::new(Mutex::new(None));
    let pass = ret.clone();
    let shutdown = rt.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()),None,Default::default()).publish(cx);
        cx.spawn(async move|c|{let job=async{
            let h=c.update(|cx|{let mut opts=main_window_options(cx);opts.show=false;opts.focus=false;cx.open_window_sync(opts,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
            h.update(c,|_,w,_|crate::capture::present_motion_fixture(w,1100.,800.))??;super::super::navigation_motion_probe::resize(h,1100.,800.,c).await?;
            paint(h,c).await?;tap(h,"pb-queue",c).await?;tap(h,"q-sessions-btn",c).await?;paint(h,c).await?;
            let first=shot_state(h,&out,"01-sessions",c)?;anyhow::ensure!(first["sessions"]==18&&first["focus"]=="workspace-name","opening state: {first}");
            if restart {
                wheel(h,"workspace-sessions-viewport",-2500.,c).await?;tap(h,"workspace-session-set-17",c).await?;
                let reopened=shot_state(h,&out,"02-restarted-name",c)?;
                anyhow::ensure!(reopened["name"]=="夜航录音" && reopened["selected"]=="set-17","new process did not read the saved name: {reopened}");
                let saved=rt.app().playback().workspace_snapshot()?;
                anyhow::ensure!(saved.data.sessions.len()==18 && saved.data.history.len()==200);
                fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"processRestarted":true,"processId":std::process::id(),"profile":profile,"sessions":18,"history":200,"renamed":"夜航录音"}))?)?;
                return Ok::<(),anyhow::Error>(());
            }
            rejected_enter(h,&out,"01c-empty-name-enter",&rt,c).await?;
            edit_name(h," \u{3000}",c).await?;
            rejected_enter(h,&out,"01d-blank-name-enter",&rt,c).await?;
            edit_name(h,"",c).await?;
            press_feedback(h,&out,&rt,c).await?;
            tap(h,"workspace-name",c).await?;
            press_key(h,"shift-tab",c)?;paint(h,c).await?;press_key(h,"tab",c)?;paint(h,c).await?;
            anyhow::ensure!(c.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("qws-focused").map(String::as_str)==Some("workspace-name")),"reverse/forward Tab did not return to the editor");
            shot_state(h,&out,"01a-keyboard-input",c)?;
            press_key(h,"tab",c)?;paint(h,c).await?;shot_state(h,&out,"01b-keyboard-session",c)?;
            press_key(h,"shift-tab",c)?;paint(h,c).await?;
            wheel(h,"workspace-sessions-viewport",-2500.,c).await?;tap(h,"workspace-session-set-17",c).await?;
            let selected=shot_state(h,&out,"02-selected",c)?;anyhow::ensure!(selected["selected"]=="set-17","tail session not selected: {selected}");
            tap(h,"workspace-delete",c).await?;let delete=shot_state(h,&out,"03-confirm",c)?;anyhow::ensure!(delete["deleting"]==true);
            tap(h,"workspace-delete-cancel",c).await?;tap(h,"workspace-name",c).await?;press_key(h,"ctrl-a",c)?;
            c.update_window(h.into(),|_,w,cx|{let mut k=Keystroke::parse("a")?;k.key_char=Some("夜航录音".into());w.dispatch_keystroke(k,cx);Ok::<_,anyhow::Error>(())})??;
            paint(h,c).await?;
            let name=shot_state(h,&out,"03a-edit",c)?;
            anyhow::ensure!(name["name"]=="夜航录音","native name edit: {name}");
            tap(h,"workspace-rename",c).await?;
            for _ in 0..12 {if twilight_core::twilight_db::queue_workspace::read(rt.app().db())?.data.sessions.iter().any(|s|s.id=="set-17"&&s.name=="夜航录音"){break} paint(h,c).await?;}
            anyhow::ensure!(twilight_core::twilight_db::queue_workspace::read(rt.app().db())?.data.sessions.iter().any(|s|s.id=="set-17"&&s.name=="夜航录音"),"name input did not enable a revision-fenced rename");
            shot_state(h,&out,"03b-renamed",c)?;tap(h,"queue-history-tab",c).await?;
            let head=shot_state(h,&out,"04-history",c)?;anyhow::ensure!(head["rows"]["first"]=="冬日录音 199","{head}");
            tap(h,"workspace-history-viewport",c).await?;press_key(h,"pagedown",c)?;paint(h,c).await?;
            let mid=shot_state(h,&out,"05-page-down",c)?;anyhow::ensure!(mid["rows"]["start"].as_u64().unwrap_or(0)>0&&mid["focus"]=="workspace-history-list","{mid}");
            press_key(h,"end",c)?;paint(h,c).await?;let tail=shot_state(h,&out,"06-tail",c)?;anyhow::ensure!(tail["rows"]["last"]=="冬日录音 000","{tail}");
            press_key(h,"home",c)?;paint(h,c).await?;
            wheel(h,"workspace-history-viewport",-840.,c).await?;let wheel_state=shot_state(h,&out,"07-wheel",c)?;anyhow::ensure!(wheel_state["rows"]["start"].as_u64().unwrap_or(0)>0);
            let lengths=[&head,&mid,&tail,&wheel_state].map(|v|v["rows"]["end"].as_u64().unwrap()-v["rows"]["start"].as_u64().unwrap());anyhow::ensure!(lengths.iter().all(|&n|n<=14),"{lengths:?}");
            let clock=rt.app().playback().snapshot().clock.state;press_key(h,"space",c)?;paint(h,c).await?;anyhow::ensure!(rt.app().playback().snapshot().clock.state==clock);
            press_key(h,"escape",c)?;paint(h,c).await?;
            anyhow::ensure!(h.update(c,|v,_,cx|v.dialogs_host.read(cx).model.active_dialog.is_none())?);
            paint(h,c).await?;tap(h,"q-sessions-btn",c).await?;paint(h,c).await?;
            let reopened=shot_state(h,&out,"08-reopen",c)?;
            anyhow::ensure!(reopened["history"]==false && reopened["selected"].is_null() && reopened["name"]=="" && reopened["focus"]=="workspace-name","remount kept stale view: {reopened}");
            wheel(h,"workspace-sessions-viewport",-2500.,c).await?;tap(h,"workspace-session-set-17",c).await?;
            let persisted=shot_state(h,&out,"09-persisted-name",c)?;
            anyhow::ensure!(persisted["name"]=="夜航录音"&&persisted["selected"]=="set-17","reopened name: {persisted}");
            save_and_tab_contract(h,&out,&rt,c).await?;
            tap(h,"workspace-name",c).await?;
            press_key(h,"escape",c)?;paint(h,c).await?;
            anyhow::ensure!(h.update(c,|v,_,cx|v.dialogs_host.read(cx).model.active_dialog.is_none())?,"Escape from input did not close");
            let re=twilight_core::twilight_db::queue_workspace::read(rt.app().db())?;
            anyhow::ensure!(re.data.sessions.len()==18&&re.data.history.len()==200);
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"profile":profile,"processId":std::process::id(),"rowsRendered":lengths,"history":200,"sessions":18,"finalHistoryId":re.data.history[0].id,"cancelDidNotDelete":true,"spaceKeptPlayback":true,"escapeClosed":true,"emptyNameEnterIgnored":true,"blankNameEnterIgnored":true,"emptyQueueEnterIgnored":true,"chineseEnterSaved":true,"sameTabClearedRestore":true,"historyTabClearedRestore":true,"selectionPreserved":true,"restoreStayedPaused":true}))?)?;
            Ok::<(),anyhow::Error>(())
        }.await;if let Err(e)=&job{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));}*pass.lock().unwrap()=Some(job);c.update(|cx|cx.quit())}).detach();
    });
    io.block_on(shutdown.shutdown_async())?;
    ret.lock().unwrap().take().unwrap()
}
