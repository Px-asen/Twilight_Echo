//! Actual OPRA disclosure controls with a local catalogue; no physical audio device.
use super::*;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{path::Path, time::Instant};
type H = WindowHandle<TwilightDesktopApp>;

fn draw(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let a = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        a.values.clear();
        a.elements.clear();
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(())
}
fn state(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(c, |app, _, cx| {
        let s = app.shared.lock().unwrap(); let m=&s.dsp_workspace;
        let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
        json!({"open":m.opra_search_open,"query":m.opra_query,"count":m.opra_profiles.len(),
            "motion":a.values.get("opra-drawer-motion").and_then(|s|serde_json::from_str::<Value>(s).ok()),
            "rects":a.elements.iter().filter(|(k,_)|k.contains("opra")).collect::<std::collections::BTreeMap<_,_>>()})
    }).map_err(Into::into)
}
fn click(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let b = a
            .elements
            .get(id)
            .and_then(|v| v.first())
            .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
        let p = point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        anyhow::ensure!(
            p.y > px(40.) && p.y < w.viewport_size().height - px(50.),
            "{id} outside viewport: {b:?}"
        );
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: p,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: p,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn visible(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..20 {
        draw(h, c)?;
        let (y, hi) = h.update(c, |_, w, cx| {
            (
                cx.global::<twilight_ui::audit::NativeUiAudit>()
                    .elements
                    .get(id)
                    .and_then(|b| b.first())
                    .map(|b| b[1] + b[3] / 2.),
                w.viewport_size().height.as_f32() - 50.,
            )
        })?;
        if y.is_some_and(|y| y > 70. && y < hi) {
            return Ok(());
        }
        c.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(40.), px(520.)),
                    delta: ScrollDelta::Pixels(point(
                        px(0.),
                        px(y.map_or(-420., |y| (hi * 0.5 - y).clamp(-600., 600.))),
                    )),
                    ..Default::default()
                }),
                cx,
            )
        })?;
        c.background_executor()
            .timer(Duration::from_millis(40))
            .await;
    }
    anyhow::bail!("cannot reveal {id}: {}", state(h, c)?)
}
fn shot(h: H, c: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, _| {
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn samples(h: H, c: &mut AsyncApp, duration: u128) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut frames = vec![];
    loop {
        draw(h, c)?;
        let mut s = state(h, c)?;
        s["ms"] = json!(start.elapsed().as_millis());
        frames.push(s);
        if start.elapsed().as_millis() >= duration {
            break;
        }
        c.background_executor()
            .timer(Duration::from_millis(8))
            .await;
    }
    Ok(frames)
}
fn moving(frames: &[Value]) -> bool {
    frames.iter().any(|s| {
        s["motion"]["progress"]
            .as_f64()
            .is_some_and(|p| p > 0.01 && p < 0.99)
    })
}
pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move|c| {
        let result=async {
            let catalogue=r#"{"type":"vendor","id":"fixture-v","data":{"name":"Fixture"}}
{"type":"product","id":"fixture-p","data":{"name":"Studio Reference","vendor_id":"fixture-v"}}
{"type":"eq","id":"fixture-eq","data":{"product_id":"fixture-p","author":"Fixture author","details":"Isolated reference curve","parameters":{"gain_db":-3.25,"bands":[{"type":"peak_dip","frequency":100,"gain_db":-2,"q":1.2}]}}}"#;
            twilight_core::opra_catalog::Catalog::cache(catalogue,&rt.app().paths().data_dir.join("opra/database_v1.jsonl"))?;
            rt.app().update_settings(|s|s.motion_preference=twilight_core::MotionPreference::Full)?;
            h.update(c,|app,w,cx| {
                app.set_active_tool(Some(TitleBarTool::Dsp),cx);
                {let mut s=app.shared.lock().unwrap();s.dsp_workspace.active_tab=twilight_ui::workspaces::AudioWorkspaceTab::Equalizer;s.dsp_workspace.eq_mode=twilight_ui::workspaces::EqMode::Parametric;s.dsp_workspace.eq_bands.truncate(2);s.dsp_workspace.opra_open=true;s.dsp_workspace.opra_search_open=false;}
                crate::capture::present_motion_fixture(w,1264.,1050.)
            })??;
            crate::app_controller::navigation_motion_probe::resize(h,1264.,1050.,c).await?;
            let _=samples(h,c,100).await?;
            visible(h,"dsp-workspace-opra-search-toggle",c).await?;
            let trigger="dsp-workspace-opra-search-toggle";let mut seq=serde_json::Map::new();
            click(h,trigger,c)?;let enter=samples(h,c,500).await?;
            anyhow::ensure!(moving(&enter),"no opening intermediate frames: {enter:?}");
            anyhow::ensure!(enter.last().unwrap()["motion"]["progress"]==1.);
            // The catalogue deliberately returns no matches for an empty query.
            visible(h,"dsp-workspace-opra-search",c).await?;
            c.update_window(h.into(),|_,w,cx| {
                let input=cx.global::<twilight_ui::audit::NativeUiAudit>().text_inputs.iter().find_map(|(id,e)|id.ends_with("dsp-workspace-opra-search").then(||e.upgrade()).flatten()).ok_or_else(||anyhow::anyhow!("OPRA input missing"))?;
                input.update(cx,|e,cx|{e.focus_native_range(0..0,w,cx);e.replace_text_in_range(Some(0..0),"Studio",w,cx);});Ok::<_,anyhow::Error>(())
            })??;
            for _ in 0..30 {let _=samples(h,c,40).await?;if state(h,c)?["count"]==1{break}}
            anyhow::ensure!(state(h,c)?["count"]==1,"local catalogue did not return Studio");
            shot(h,c,&out,"expanded")?;
            visible(h,trigger,c).await?;click(h,trigger,c)?;let leave=samples(h,c,500).await?;
            anyhow::ensure!(moving(&leave)&&leave.last().unwrap()["motion"]["progress"]==0.);
            shot(h,c,&out,"collapsed")?;
            click(h,trigger,c)?;let first=samples(h,c,65).await?;
            let before=first.last().unwrap()["motion"]["progress"].as_f64().unwrap();
            anyhow::ensure!(before>0.&&before<1.);
            shot(h,c,&out,"opening-midpoint")?;
            click(h,trigger,c)?;let reverse=samples(h,c,500).await?;
            anyhow::ensure!(reverse.first().unwrap()["motion"]["progress"].as_f64().unwrap()>0.&&reverse.last().unwrap()["motion"]["progress"]==0.);
            click(h,trigger,c)?;let _=samples(h,c,500).await?;
            anyhow::ensure!(state(h,c)?["query"]=="Studio"&&state(h,c)?["count"]==1,"search state lost on reopen");
            shot(h,c,&out,"resumed")?;
            for key in ["enter","space"] {
                c.update_window(h.into(),|_,w,cx|{let stroke=Keystroke::parse(key)?;w.dispatch_keystroke(stroke.clone(),cx);w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent{keystroke:stroke}),cx);Ok::<_,anyhow::Error>(())})??;
                let _=samples(h,c,500).await?;
                anyhow::ensure!(state(h,c)?["open"]==(key=="space"),"{key} did not toggle once");
            }
            seq.insert("enter".into(),json!(enter));seq.insert("leave".into(),json!(leave));seq.insert("reverse".into(),json!({"before":first,"after":reverse}));
            for (name,pref) in [("reduced",twilight_core::MotionPreference::Reduced),("off",twilight_core::MotionPreference::Off)] {
                rt.app().update_settings(|s|s.motion_preference=pref)?;
                h.update(c,|app,_,cx|{app.apply_theme_and_menu(twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,twilight_theme::ThemeMode::Light,false,cx);app.sync_shell_chrome(cx);})?;
                visible(h,trigger,c).await?;click(h,trigger,c)?;let close=samples(h,c,160).await?;
                click(h,trigger,c)?;let open=samples(h,c,160).await?;
                anyhow::ensure!(!moving(&close)&&!moving(&open),"{name} still changes geometry gradually");
                seq.insert(name.into(),json!({"open":open,"close":close}));
            }
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"retained":state(h,c)?,"sequence":seq}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result {let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=shot(h,c,&out,"failure");}
        let _=c.update_window(h.into(),|_,w,_|w.remove_window());let _=rt.app().prepare_shutdown();*done.lock().unwrap()=Some(result);c.update(|cx|cx.quit());
    }).detach();
}
