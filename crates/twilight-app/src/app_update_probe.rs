//! Real settings controls with supplied updater observations; no release service or installer runs.
use super::*;
use gpui::{prelude::*, *};
use serde_json::Value;
use std::path::Path;
use twilight_ui::workspaces::settings_workspace::UpdatesSettingsCommand;
use twilight_win32::updater::{AppUpdateCheckResult, AppUpdateSnapshot};

pub(super) fn snapshot(checking: bool) -> AppUpdateSnapshot {
    AppUpdateSnapshot {
        checking,
        check: Some(AppUpdateCheckResult {
            has_update: true,
            current_version: "0.1.0".into(),
            latest_version: Some("1.2.3".into()),
            release_notes: Some("更新内容\n\n改进音乐库浏览与键盘操作。\n保留播放状态并完善界面反馈。\n\nChanges\nKeyboard navigation and playback state.".into()),
            published_at: Some("2026-12-05T00:00:00Z".into()),
            asset_size: Some(64 * 1024 * 1024),
            has_checksum: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    }
}
fn supply(h: H, rt: &Arc<TwilightRuntime>, checking: bool, c: &mut AsyncApp) -> anyhow::Result<()> {
    let observation = snapshot(checking);
    c.update(|cx| SessionContext::new(Some(rt.clone()), None, observation.clone()).publish(cx));
    h.update(c, |a, _, _| {
        super::super::settings_controller::project_update_snapshot(
            &observation,
            &mut a.shared.lock().unwrap().settings_workspace.updates,
        )
    })?;
    Ok(())
}
fn draw(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    c.update_window(h.into(), |_, w, cx| {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .clear();
        w.refresh();
        w.draw(cx).clear(cx);
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        serde_json::from_str::<Value>(a.values.get("app-update-spinner").unwrap())
            .map_err(Into::into)
    })?
}
fn key(h: H, key: &'static str, up: bool, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, c| {
        let k = Keystroke::parse(key)?;
        if up {
            w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: k }), c);
        } else {
            w.dispatch_keystroke(k, c);
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn notes(h: H, c: &mut AsyncApp) -> anyhow::Result<bool> {
    h.update(c, |a, _, _| {
        a.shared
            .lock()
            .unwrap()
            .settings_workspace
            .updates
            .notes_open
    })
    .map_err(Into::into)
}
async fn settle(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.background_executor()
        .timer(Duration::from_millis(80))
        .await;
    draw(h, c)?;
    Ok(())
}
async fn click_notes(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..12 {
        draw(h, c)?;
        let clicked = c.update_window(h.into(), |_, w, c| -> anyhow::Result<bool> {
            let b = c
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get("app-update-notes-toggle")
                .and_then(|v| v.first())
                .copied()
                .ok_or_else(|| anyhow::anyhow!("release notes missing"))?;
            let p = point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
            if p.y < px(40.) || p.y > w.viewport_size().height - px(20.) {
                w.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: point(px(760.), px(410.)),
                        delta: ScrollDelta::Pixels(point(
                            px(0.),
                            if p.y < px(40.) { px(300.) } else { px(-300.) },
                        )),
                        ..Default::default()
                    }),
                    c,
                );
                return Ok(false);
            }
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: p,
                    ..Default::default()
                }),
                c,
            );
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
            Ok(true)
        })??;
        if clicked {
            return Ok(());
        }
        c.background_executor()
            .timer(Duration::from_millis(35))
            .await;
    }
    anyhow::bail!("release notes did not enter viewport")
}
fn shot(h: H, c: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, _| -> anyhow::Result<()> {
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok(())
    })??;
    Ok(())
}
fn pointer(h: H, suffix: &str, action: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, c| -> anyhow::Result<()> {
        let b = c
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .iter()
            .find(|(k, _)| k.ends_with(suffix))
            .and_then(|(_, v)| v.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing {suffix}"))?;
        let p = if action == "release-out" {
            point(px(12.), px(12.))
        } else {
            point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.))
        };
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            c,
        );
        if action == "down" || action == "click" {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
        }
        if action == "click" || action == "release-out" {
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                c,
            );
        }
        Ok(())
    })??;
    Ok(())
}
fn button_state(suffix: &str, c: &mut AsyncApp) -> Value {
    c.update(|c| {
        c.global::<twilight_ui::audit::NativeUiAudit>()
            .values
            .iter()
            .find(|(k, _)| k.ends_with(suffix))
            .and_then(|(_, v)| serde_json::from_str(v).ok())
            .unwrap()
    })
}
fn pending_reminders(h: H, c: &mut AsyncApp) -> anyhow::Result<usize> {
    h.update(c, |a, _, _| {
        a.event_queue
            .lock()
            .unwrap()
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    AppEvent::SettingsDomainEvent(
                        super::super::settings_controller::Event::Updates(
                            UpdatesSettingsCommand::DismissLater
                        )
                    )
                )
            })
            .count()
    })
    .map_err(Into::into)
}
fn motion(h: H, rt: &TwilightRuntime, mode: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    rt.app().update_settings(|s| {
        s.motion_preference = match mode {
            "reduced" => twilight_core::MotionPreference::Reduced,
            "off" => twilight_core::MotionPreference::Off,
            _ => twilight_core::MotionPreference::Full,
        };
    })?;
    h.update(c, |a, w, cx| {
        a.sync_shell_chrome(cx);
        a.refresh_settings_projection();
        w.refresh();
    })?;
    Ok(())
}
pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move|c|{
        let result=async{
            motion(h,&rt,"full",c)?;
            h.update(c,|a,w,c|{a.set_active_tool(Some(TitleBarTool::Settings),c);let mut s=a.shared.lock().unwrap();s.settings_workspace.active_section=SettingsSectionKey::Updates;s.settings_workspace.appearance.motion_preference="full".into();crate::capture::present_motion_fixture(w,1264.,1050.)})??;
            super::super::navigation_motion_probe::resize(h,1264.,1050.,c).await?;
            supply(h,&rt,false,c)?;for _ in 0..3{draw(h,c)?;c.background_executor().timer(Duration::from_millis(40)).await;}
            click_notes(h,c).await?;settle(h,c).await?;anyhow::ensure!(notes(h,c)?,"mouse did not open notes");
            let summary_focus=c.update_window(h.into(),|_,w,c|w.focused(c).unwrap())?;
            key(h,"tab",false,c)?;key(h,"tab",true,c)?;draw(h,c)?;
            anyhow::ensure!(!c.update_window(h.into(),|_,w,_|summary_focus.is_focused(w))?,"Tab did not leave notes");
            key(h,"shift-tab",false,c)?;key(h,"shift-tab",true,c)?;draw(h,c)?;
            anyhow::ensure!(c.update_window(h.into(),|_,w,_|summary_focus.is_focused(w))?,"Shift+Tab did not return to notes");
            key(h,"space",false,c)?;settle(h,c).await?;anyhow::ensure!(notes(h,c)?,"space activated before release");
            key(h,"space",true,c)?;settle(h,c).await?;anyhow::ensure!(!notes(h,c)?,"space release did not close notes");
            key(h,"enter",false,c)?;key(h,"enter",true,c)?;settle(h,c).await?;anyhow::ensure!(notes(h,c)?,"Enter did not reopen notes");
            shot(h,c,&out,"notes-expanded")?;
            let mut row_motion=serde_json::Map::new();
            for mode in ["full","reduced","off"] {
                motion(h,&rt,mode,c)?;
                pointer(h,"-upd-auto-row","release-out",c)?;
                c.background_executor().timer(Duration::from_millis(180)).await;draw(h,c)?;
                pointer(h,"-upd-auto-row","hover",c)?;
                let mut rows=vec![];
                for _ in 0..5 {draw(h,c)?;rows.push(button_state("-upd-auto-row",c));c.background_executor().timer(Duration::from_millis(40)).await;}
                anyhow::ensure!(rows.last().unwrap()["mix"]==1.,"{mode} preference hover missing");
                if mode=="full" {anyhow::ensure!(rows.iter().any(|s|s["mix"].as_f64().is_some_and(|v|v>0.&&v<1.)),"{mode} preference hover transition missing");}
                else {anyhow::ensure!(rows.iter().all(|s|s["mix"]==1.),"{mode} preference hover must snap");}
                key(h,"tab",false,c)?;key(h,"tab",true,c)?;draw(h,c)?;
                c.background_executor().timer(Duration::from_millis(180)).await;draw(h,c)?;
                let focused=button_state("-upd-auto-row",c);
                anyhow::ensure!(focused["focused"]==true && (focused["mix"].as_f64().unwrap()-0.82).abs()<0.001,"{mode} preference focus feedback missing");
                shot(h,c,&out,&format!("preference-{mode}"))?;
                key(h,"shift-tab",false,c)?;key(h,"shift-tab",true,c)?;
                row_motion.insert(mode.into(),json!({"hover":rows,"focus":focused}));
            }
            motion(h,&rt,"full",c)?;
            pointer(h,"-upd-check","hover",c)?;
            let mut hover=vec![];
            for _ in 0..6 {
                draw(h,c)?;
                hover.push(button_state("-upd-check",c));
                c.background_executor().timer(Duration::from_millis(40)).await;
            }
            anyhow::ensure!(hover.iter().any(|s|s["hover"].as_f64().is_some_and(|v|v>0.&&v<1.)),"update button missing hover transition");
            anyhow::ensure!(hover.last().unwrap()["hover"]==1.);
            shot(h,c,&out,"button-hover")?;
            let mut presses=serde_json::Map::new();
            for mode in ["full","reduced","off"] {
                motion(h,&rt,mode,c)?;
                draw(h,c)?;pointer(h,"-upd-check","down",c)?;
                let mut rows=vec![];
                let press_started=Instant::now();
                for _ in 0..12 {draw(h,c)?;let mut row=button_state("-upd-check",c);row["atMs"]=json!(press_started.elapsed().as_secs_f64()*1000.);rows.push(row);c.background_executor().timer(Duration::from_millis(10)).await;}
                fs::write(out.join(format!("press-{mode}.json")),serde_json::to_vec_pretty(&rows)?)?;
                anyhow::ensure!((rows.last().unwrap()["opacity"].as_f64().unwrap()-0.8).abs()<0.001,"{mode} press feedback missing");
                if mode=="reduced" {anyhow::ensure!(rows.iter().any(|s|s["opacity"].as_f64().is_some_and(|v|v>0.80001&&v<0.99999)),"reduced press did not transition");}
                presses.insert(mode.into(),json!(rows));
                pointer(h,"-upd-check","release-out",c)?;
                c.background_executor().timer(Duration::from_millis(170)).await;draw(h,c)?;
            }
            let baseline=pending_reminders(h,c)?;
            pointer(h,"-upd-later","click",c)?;draw(h,c)?;
            anyhow::ensure!(pending_reminders(h,c)?==baseline+1,"reminder mouse activation count");
            key(h,"space",false,c)?;draw(h,c)?;
            anyhow::ensure!(pending_reminders(h,c)?==baseline+1,"reminder Space activated before release");
            key(h,"space",true,c)?;draw(h,c)?;
            anyhow::ensure!(pending_reminders(h,c)?==baseline+2,"reminder Space activation count");
            key(h,"enter",false,c)?;key(h,"enter",true,c)?;draw(h,c)?;
            anyhow::ensure!(pending_reminders(h,c)?==baseline+3,"reminder Enter activation count");
            settle(h,c).await?;
            supply(h,&rt,true,c)?;
            c.update_window(h.into(),|_,w,c|w.dispatch_event(PlatformInput::Scroll(ScrollEvent{position:point(px(760.),px(410.)),delta:ScrollDelta::Pixels(point(px(0.),px(10000.))),..Default::default()}),c))?;
            let mut samples=serde_json::Map::new();
            for mode in ["full","reduced","off"]{
                motion(h,&rt,mode,c)?;
                let mut rows=vec![];
                for i in 0..5 {rows.push(draw(h,c)?);if i==2{shot(h,c,&out,mode)?;}c.background_executor().timer(Duration::from_millis(50)).await;}
                if mode=="off" {anyhow::ensure!(rows.iter().all(|v|v["turn"]==0.));}
                else {anyhow::ensure!(rows.windows(2).any(|r|r[0]["turn"]!=r[1]["turn"]),"spinner did not animate in {mode}");anyhow::ensure!(rows.last().unwrap()["period"]==if mode=="full" {2.} else {4.});}
                samples.insert(mode.into(),json!(rows));
            }
            supply(h,&rt,false,c)?;let idle=draw(h,c)?;anyhow::ensure!(idle["busy"]==false&&idle["turn"]==0.);
            h.update(c,|a,_,cx|{a.apply_theme_and_menu(twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,twilight_theme::ThemeMode::Dark,false,cx);a.sync_shell_chrome(cx);})?;
            settle(h,c).await?;shot(h,c,&out,"dark")?;
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"mouseNotes":true,"spaceRelease":true,"enterNotes":true,"preferenceRows":row_motion,"buttonHover":hover,"buttonPress":presses,"singleActivations":true,"spinner":samples,"idle":idle}))?)?;Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=shot(h,c,&out,"failure");}
        let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|cx|cx.quit());
    }).detach();
}
