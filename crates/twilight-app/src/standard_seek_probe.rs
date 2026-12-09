//! Drive the standard timeline through its own HWND with the production queue on Bridge PCM.
use super::*;
use gpui::{prelude::*, *};
use serde_json::Value;
use std::path::Path;
use twilight_core::PlaybackOrderMode;

fn draw(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(())
}
fn pose(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(c, |_, w, cx| {
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let mut p: Value = serde_json::from_str(
            a.values
                .get("standard-seek-pose")
                .ok_or_else(|| anyhow::anyhow!("no standard seek control"))?,
        )?;
        p["rects"] = json!(
            a.elements
                .iter()
                .filter(|(k, _)| k.starts_with("pb-standard-"))
                .collect::<std::collections::BTreeMap<_, _>>()
        );
        use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
        let hwnd = crate::capture::extract_window_hwnd(w).unwrap();
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(hwnd, &mut r)?;
            anyhow::ensure!(
                IsWindowVisible(hwnd).as_bool() && GetForegroundWindow() != hwnd && r.right < 0
            );
        }
        Ok::<_, anyhow::Error>(p)
    })?
}
async fn samples(h: H, c: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    let started = std::time::Instant::now();
    let mut out = vec![];
    loop {
        draw(h, c)?;
        let mut p = pose(h, c)?;
        p["ms"] = json!(started.elapsed().as_millis());
        out.push(p);
        if started.elapsed().as_millis() >= 240 {
            break;
        }
        c.background_executor()
            .timer(Duration::from_millis(8))
            .await;
    }
    Ok(out)
}
fn pointer(h: H, action: &str, ratio: f32, pressed: bool, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get("pb-standard-seek")
            .ok_or_else(|| anyhow::anyhow!("no seek bounds"))?[0];
        let p = point(px(b[0] + b[2] * ratio), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            match action {
                "down" => PlatformInput::MouseDown(MouseDownEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                "up" => PlatformInput::MouseUp(MouseUpEvent {
                    position: p,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                _ => PlatformInput::MouseMove(MouseMoveEvent {
                    position: p,
                    pressed_button: pressed.then_some(MouseButton::Left),
                    ..Default::default()
                }),
            },
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn key(h: H, k: &'static str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let k = Keystroke::parse(k)?;
        w.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: k.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: k }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn shot(h: H, c: &mut AsyncApp, out: &Path, n: &str) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, _| {
        w.render_to_image()?.save(out.join(format!("{n}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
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
            let pb=rt.app().playback();
            anyhow::ensure!(pb.native().unwrap().router.committed_config().output.as_str()=="bridge-pcm");
            rt.app().update_settings(|s|s.motion_preference=twilight_core::MotionPreference::Full)?;
            pb.pause()?;pb.set_volume(0.)?;
            let peaks="/4AgwP+AIMD/gCDA".repeat(10);
            let current=pb.snapshot().window.unwrap().current.unwrap();let mut snap:Value=current.snapshot_json.as_deref().and_then(|s|serde_json::from_str(s).ok()).unwrap_or(json!({}));
            snap["waveformPeaks"]=json!(peaks);let input=twilight_core::twilight_db::queue::QueueInsertItem{track_id:"a1".into(),snapshot_json:Some(snap.to_string())};
            pb.load_tracks(&[input],0,PlaybackOrderMode::ListLoop,"waveform",false)?;pb.seek(36.6)?;
            let queue=pb.snapshot().window.unwrap();let occurrence=queue.current.as_ref().unwrap().entry_id.clone();
            let a=pb.set_ab_loop_a(pb.ab_loop_state().revision,&occurrence,Some(45.))?;
            pb.set_ab_loop_b(a.revision,&occurrence,Some(83.))?;
            h.update(c,|v,w,cx|{v.set_active_tool(None,cx);v.project_playback(&rt,&pb.snapshot(),cx);crate::capture::present_motion_fixture(w,1264.,727.)})??;
            crate::app_controller::navigation_motion_probe::resize(h,1264.,727.,c).await?;
            let mut states=serde_json::Map::new();
            macro_rules! record {($k:expr)=>{{let v=samples(h,c).await?;states.insert($k.into(),json!(&v));fs::write(out.join("sequence.json"),serde_json::to_vec_pretty(&states)?)?;v}}}
            let rest=record!("base");let base=rest.last().unwrap();anyhow::ensure!(base["alpha"].as_array().is_some_and(|a|a.len()==120),"seeded waveform not projected");
            let r=&base["rects"]["pb-standard-track-visual"][0];let fill=&base["rects"]["pb-standard-track-fill"][0];
            anyhow::ensure!((r[3].as_f64().unwrap()-3.).abs()<1. && (fill[2].as_f64().unwrap()/r[2].as_f64().unwrap()-0.2).abs()<0.01,"missing underlying progress");
            shot(h,c,&out,"wave-rest")?;
            pointer(h,"move",0.25,false,c)?;let hover=record!("hover");anyhow::ensure!(hover.iter().any(|f|f["height"].as_f64().is_some_and(|n|n>3.01&&n<6.99))&&hover.last().unwrap()["height"]==7.);
            let before=pb.snapshot().clock;pointer(h,"down",0.2,false,c)?;draw(h,c)?;pointer(h,"move",0.75,true,c)?;let drag=record!("drag");
            let held=pb.snapshot().clock;anyhow::ensure!(held.epoch==before.epoch&&(held.position-before.position).abs()<0.01,"scrub committed before release");
            anyhow::ensure!(drag.iter().any(|f|f["alpha"][60].as_f64().is_some_and(|v|v>0.25&&v<0.81)));
            shot(h,c,&out,"wave-drag")?;pointer(h,"up",0.75,false,c)?;let _=record!("released");anyhow::ensure!((pb.snapshot().clock.position-137.25).abs()<0.2);
            pb.clear_ab_loop(Some(pb.ab_loop_state().revision),Some(&occurrence))?;pb.seek(36.6)?;
            h.update(c,|v,_,cx|v.project_playback(&rt,&pb.snapshot(),cx))?;pointer(h,"move",-0.2,false,c)?;let _=samples(h,c).await?;
            let mut positions=vec![];
            for (name,k,want) in [("page-up","pageup",54.9),("page-down","pagedown",36.6),("arrow","right",36.7)]{
                key(h,k,c)?;let f=record!(name);let pos=pb.snapshot().clock.position;positions.push(pos);anyhow::ensure!((pos-want).abs()<0.04,"{name} reached {pos}, wanted {want}");
                anyhow::ensure!(f.last().unwrap()["keyboard"]==true);
            }
            shot(h,c,&out,"keyboard-focus")?;
            pb.seek(36.6)?;h.update(c,|v,_,cx|v.project_playback(&rt,&pb.snapshot(),cx))?;let _=samples(h,c).await?;
            pb.seek(38.43)?;h.update(c,|v,_,cx|v.project_playback(&rt,&pb.snapshot(),cx))?;let small=record!("small-fill");
            let visual=|f:&Value|{let r=&f["rects"];r["pb-standard-track-fill"][0][2].as_f64().unwrap()/r["pb-standard-track-visual"][0][2].as_f64().unwrap()};
            anyhow::ensure!(small.iter().any(|f|visual(f)>0.2002&&visual(f)<0.2097),"small update jumped without smoothing");
            pb.seek(91.5)?;h.update(c,|v,_,cx|v.project_playback(&rt,&pb.snapshot(),cx))?;let large=record!("large-fill");
            anyhow::ensure!(large.iter().all(|f|(visual(f)-0.5).abs()<0.003),"large seek did not snap");
            for (tier,pref) in [("reduced",twilight_core::MotionPreference::Reduced),("off",twilight_core::MotionPreference::Off)] {
                rt.app().update_settings(|s|s.motion_preference=pref)?;
                pb.seek(36.6)?;h.update(c,|v,_,cx|{
                    v.apply_theme_and_menu(twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,twilight_theme::ThemeMode::Light,false,cx);
                    v.project_playback(&rt,&pb.snapshot(),cx);
                })?;let _=samples(h,c).await?;
                pb.seek(38.43)?;h.update(c,|v,_,cx|v.project_playback(&rt,&pb.snapshot(),cx))?;
                let immediate=record!(tier);anyhow::ensure!(immediate.iter().all(|f|(visual(f)-0.21).abs()<0.003),"{tier} did not snap");
            }
            let kept=pb.snapshot().clock;
            pointer(h,"down",0.4,false,c)?;pointer(h,"move",0.85,true,c)?;draw(h,c)?;
            key(h,"tab",c)?;draw(h,c)?;pointer(h,"up",0.85,false,c)?;let cancelled=record!("focus-cancel");
            anyhow::ensure!(pb.snapshot().clock.epoch==kept.epoch && cancelled.last().unwrap()["dragging"]==false,"focus loss committed old preview");
            let mut flat=serde_json::Map::new();
            for (mode,id) in [("mini","pb-mini-seek"),("compact","pb-compact-seek")] {
                rt.app().update_settings(|s|s.player_bar=Some(json!({"mode":mode,"modeSource":"user","visibility":"visible"})))?;
                pb.seek(36.6)?;h.update(c,|v,_,cx|{v.sync_shell_chrome(cx);v.project_playback(&rt,&pb.snapshot(),cx);})?;
                let mut mark=None;
                for _ in 0..12{draw(h,c)?;mark=c.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|b|b.first().copied()));if mark.is_some(){break;}c.background_executor().timer(Duration::from_millis(25)).await;}
                let b=mark.ok_or_else(||anyhow::anyhow!("{mode} did not expose its flat seek input"))?;
                c.update_window(h.into(),|_,w,cx|{let p=point(px(b[0]+b[2]*0.2),px(b[1]+b[3]/2.));w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:p,..Default::default()}),cx);w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),cx);w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position:p,button:MouseButton::Left,click_count:1,..Default::default()}),cx);})?;
                c.background_executor().timer(Duration::from_millis(140)).await;draw(h,c)?;key(h,"pageup",c)?;c.background_executor().timer(Duration::from_millis(150)).await;draw(h,c)?;
                let up=pb.snapshot().clock.position;anyhow::ensure!((up-54.9).abs()<0.15,"{mode} PageUp went to {up}");
                key(h,"pagedown",c)?;c.background_executor().timer(Duration::from_millis(150)).await;let down=pb.snapshot().clock.position;anyhow::ensure!((down-36.6).abs()<0.15,"{mode} PageDown went to {down}");flat.insert(mode.into(),json!([up,down]));
            }
            let after=pb.snapshot().window.unwrap();anyhow::ensure!(queue.queue.id==after.queue.id && occurrence==after.current.as_ref().unwrap().entry_id);
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"positions":positions,"queueUnchanged":true,"dragHeld":held.position,"release":137.25,"sourceBars":120,"flat":flat,"sequence":states}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),e.to_string());let _=shot(h,c,&out,"failure");}
        let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|cx|cx.quit());
    }).detach();
}
