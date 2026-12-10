//! Real Home progress, saved CSS and process-local pointer cancellation.
use super::*;
use appearance_controller::Event;
use playing_css_probe::{event, frames};
use serde_json::Value;
use twilight_theme::WorkshopProject;

fn pointer(
    h: H,
    marker: Option<&str>,
    fraction: f32,
    button: Option<bool>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let p = if let Some(id) = marker {
            let b = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|v| v.first())
                .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
            gpui::point(
                px((b[0] + b[2] * fraction).round()),
                px((b[1] + b[3] / 2.).round()),
            )
        } else {
            gpui::point(px(1220.), px(75.))
        };
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        if let Some(down) = button {
            w.dispatch_event(
                if down {
                    gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                        button: gpui::MouseButton::Left,
                        position: p,
                        click_count: 1,
                        ..Default::default()
                    })
                } else {
                    gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                        button: gpui::MouseButton::Left,
                        position: p,
                        click_count: 1,
                        ..Default::default()
                    })
                },
                cx,
            );
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let (value,image)=capture_memory(h,name,cx)?;
    image.save(out.join(format!("{name}.png")))?;
    fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&value)?)?;
    Ok(value)
}
fn capture_memory(h: H, name: &str, cx: &mut AsyncApp) -> anyhow::Result<(Value,image::RgbaImage)> {
    let (image,draw_ms,readback_ms,style_profile)=cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        if std::env::var_os("TWILIGHT_GPUI_STYLE_PROFILE").is_some() { twilight_ui::native_style_scope::profile::begin(); }
        let started=std::time::Instant::now();
        w.refresh();
        w.draw(cx).clear(cx);
        let drawn=std::time::Instant::now();
        let style_profile=twilight_ui::native_style_scope::profile::finish();
        let image=w.render_to_image()?;
        Ok::<_, anyhow::Error>((image,(drawn-started).as_secs_f64()*1000.,drawn.elapsed().as_secs_f64()*1000.,style_profile))
    })??;
    let value=h.update(cx,|app,w,cx|{
        let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let prefix=format!("window:{:?}:",w.window_handle().window_id());
        let styles=cx.try_global::<twilight_ui::native_style_scope::NativeStyleAudit>().map(|audit| {
            audit.0.lock().iter().filter_map(|(k,v)|k.strip_prefix(&prefix).filter(|s|s.starts_with("hero-progress")||*s=="hero-time").map(|k|(k.to_owned(),json!({"properties":v.properties,"font":v.font_px,"variables":v.variables})))).collect::<std::collections::BTreeMap<_,_>>()
        });
        let playback=app.runtime.as_ref().unwrap().app().playback().snapshot();
        json!({"name":name,"captureTiming":{"drawMs":draw_ms,"readbackMs":readback_ms,"styleProfile":style_profile},"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],
            "marks":audit.elements.iter().filter(|(k,_)|k.starts_with("home-hero")||k.starts_with("home-control-paint")||k.starts_with("appearance-local-home-play")).collect::<std::collections::BTreeMap<_,_>>(),
            "values":audit.values.iter().filter(|(k,_)|k.starts_with("home-control")).collect::<std::collections::BTreeMap<_,_>>(),
            "styles":styles,"fullStyleAuditEnabled":styles.is_some(),
            "clock":playback.clock,"queue":playback.window.as_ref().map(|q|&q.queue),"projected":app.local_pages.read(cx).model.playback})
    })?;
    Ok((value,image))
}
async fn home(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.set_active_tool(None, cx);
        push_event(
            &app.event_queue,
            AppEvent::Shell(ShellAction::SelectPage("local-home".into())),
        );
        if app.shell.read(cx).model.menu_open {
            push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu));
        }
    })?;
    frames(h, cx).await
}
pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move|cx|{
        let result=async{
            let source:Value=serde_json::from_slice(&fs::read(std::env::var("TWILIGHT_GPUI_HOME_TRANSPORT_CSS")?)?)?;
            library_css_probe::safe(&rt)?;
            rt.app().playback().pause()?;rt.app().playback().seek(0.)?;
            rt.app().update_settings(|s|s.player_bar=Some(json!({"mode":"standard","modeSource":"user","visibility":"hidden"})))?;
            h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::BarEdited(false)))?;
            home_shortcuts_probe::resize(h,1264,727,cx).await?;home(h,cx).await?;
            let queue=rt.app().playback().snapshot().window.unwrap().queue;
            let mut records=Vec::new();
            let motion_only=std::env::var_os("TWILIGHT_GPUI_HOME_MOTION_ONLY").is_some();
            let mut seek=0.;
            if !motion_only {
            pointer(h,None,0.,None,cx)?;frames(h,cx).await?;records.push(capture(h,&out,"progress-baseline",cx)?);
            pointer(h,Some("home-hero-seek"),0.5,None,cx)?;frames(h,cx).await?;records.push(capture(h,&out,"progress-hover",cx)?);
            pointer(h,Some("home-hero-seek"),0.317,Some(true),cx)?;pointer(h,Some("home-hero-seek"),0.317,Some(false),cx)?;
            frames(h,cx).await?;pointer(h,None,0.,None,cx)?;frames(h,cx).await?;records.push(capture(h,&out,"progress-seek",cx)?);
            seek=rt.app().playback().snapshot().clock.position;
            let source_seek=source["records"][2]["state"]["clock"].as_f64().unwrap();
            anyhow::ensure!((seek-source_seek).abs()<0.01 && seek.floor()==source_seek.floor(),"Home seek/visible second drift: native={seek}, source={source_seek}");
            let cases:Value=serde_json::from_slice(&fs::read(".cache/parity/batch97-20261129/home-controls-source-r1/home-css-cases.json")?)?;
            let mut project:WorkshopProject=serde_json::from_value(cases[0]["project"].clone())?;
            project.css=source["authored"].as_str().unwrap().into();
            h.update(cx,|app,_,cx|{app.shared.lock().unwrap().draft_bar.update(cx,|bar,_|bar.reload());app.set_active_tool(Some(TitleBarTool::Appearance),cx);})?;
            frames(h,cx).await?;
            event(h,Event::WorkshopImported(Ok(project)),cx).await?;
            let generation=h.update(cx,|app,_,_|app.appearance_domain.workshop_save_generation)?;
            event(h,Event::WorkshopSaveDraft(generation),cx).await?;
            home_shelves_css_probe::apply_workshop(h,&rt,cx).await?;home(h,cx).await?;
            records.push(capture(h,&out,"progress-authored",cx)?);
            pointer(h,Some("home-hero-seek"),0.5,None,cx)?;frames(h,cx).await?;records.push(capture(h,&out,"progress-authored-hover",cx)?);
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
            let reopened=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.css.clone())?;
            anyhow::ensure!(reopened==source["authored"].as_str().unwrap(),"Home progress CSS lost on reopen");
            event(h,Event::WorkshopUninstall,cx).await?;home(h,cx).await?;
            pointer(h,None,0.,None,cx)?;frames(h,cx).await?;records.push(capture(h,&out,"progress-restored",cx)?);
            rt.app().update_settings(|s|s.player_bar=Some(json!({"mode":"standard","modeSource":"user","visibility":"visible"})))?;
            h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::BarEdited(false)))?;frames(h,cx).await?;
            records.push(capture(h,&out,"button-baseline",cx)?);
            pointer(h,Some("appearance-local-home-play"),0.5,None,cx)?;frames(h,cx).await?;records.push(capture(h,&out,"button-hover",cx)?);
            pointer(h,Some("appearance-local-home-play"),0.5,Some(true),cx)?;frames(h,cx).await?;records.push(capture(h,&out,"button-pressed",cx)?);
            anyhow::ensure!(rt.app().playback().snapshot().clock.state!=twilight_core::playback::PlaybackTransportState::Playing,"mouseDown prematurely played");
            pointer(h,None,0.,Some(false),cx)?;frames(h,cx).await?;records.push(capture(h,&out,"button-released-outside",cx)?);
            } else {
                rt.app().update_settings(|s|s.player_bar=Some(json!({"mode":"standard","modeSource":"user","visibility":"visible"})))?;
                h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::BarEdited(false)))?;frames(h,cx).await?;
                if std::env::var_os("TWILIGHT_GPUI_HOME_MOTION_COLOR").is_some() {
                    let cases:Value=serde_json::from_slice(&fs::read(".cache/parity/batch97-20261129/home-controls-source-r1/home-css-cases.json")?)?;
                    let mut project:WorkshopProject=serde_json::from_value(cases[0]["project"].clone())?;
                    project.css=".home .transport-button.transport-play{color:#ffe3a1!important}.home .transport-button.transport-play:hover{color:#bcecff!important}".into();
                    h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
                    event(h,Event::WorkshopImported(Ok(project)),cx).await?;
                    home_shelves_css_probe::apply_workshop(h,&rt,cx).await?;home(h,cx).await?;
                }
                pointer(h,None,0.,None,cx)?;frames(h,cx).await?;
                capture(h,&out,"button-motion-baseline",cx)?;
            }
            if std::env::var_os("TWILIGHT_GPUI_HOME_MOTION").is_some() {
                // Static captures above retain the full computed-style receipt.
                // The animation uses the same production window and CSS, but
                // does not repeatedly deep-copy every component's style map.
                cx.update(|cx|cx.remove_global::<twilight_ui::native_style_scope::NativeStyleAudit>());
                let started=std::time::Instant::now();
                let mut motion=Vec::new();
                let mut images=Vec::new();
                pointer(h,Some("appearance-local-home-play"),0.5,None,cx)?;
                for i in 0..3 {
                    cx.background_executor().timer(std::time::Duration::from_millis(25)).await;
                    let name=format!("button-motion-hover-{i}");
                    let (state,image)=capture_memory(h,&name,cx)?;images.push((name,image));
                    motion.push(json!({"elapsed":started.elapsed().as_secs_f64(),"state":state}));
                }
                pointer(h,Some("appearance-local-home-play"),0.5,Some(true),cx)?;
                let pressed_at=started.elapsed().as_secs_f64();
                let (state,image)=capture_memory(h,"button-motion-press-0",cx)?;images.push(("button-motion-press-0".into(),image));
                motion.push(json!({"elapsed":started.elapsed().as_secs_f64(),"state":state}));
                pointer(h,None,0.,Some(false),cx)?;
                let reversed_at=started.elapsed().as_secs_f64();
                for i in 0..3 {
                    cx.background_executor().timer(std::time::Duration::from_millis(25)).await;
                    let name=format!("button-motion-release-{i}");
                    let (state,image)=capture_memory(h,&name,cx)?;images.push((name,image));
                    motion.push(json!({"elapsed":started.elapsed().as_secs_f64(),"state":state}));
                }
                frames(h,cx).await?;capture(h,&out,"button-motion-restored",cx)?;
                fs::write(out.join("motion.json"),serde_json::to_vec_pretty(&motion)?)?;
                fs::write(out.join("motion-inputs.json"),serde_json::to_vec_pretty(&json!({"pressedAt":pressed_at,"reversedAt":reversed_at,"interruptionMs":(reversed_at-pressed_at)*1000.,"reversedDuringTransition":reversed_at-pressed_at<0.160}))?)?;
                for (name,image) in images {image.save(out.join(format!("{name}.png")))?;}
                anyhow::ensure!(reversed_at-pressed_at<0.160,"motion input missed the active transition: {}ms",(reversed_at-pressed_at)*1000.);
                let poses=motion.iter().filter_map(|frame|frame["state"]["values"]["home-control-motion-home-hero-play"].as_str().and_then(|s|serde_json::from_str::<Value>(s).ok())).collect::<Vec<_>>();
                anyhow::ensure!(poses.iter().any(|pose|pose["scale"].as_f64().is_some_and(|scale|scale>0.9701&&scale<0.9999)),"motion screenshots missed intermediate scale; inspect saved frame timings");
                if std::env::var_os("TWILIGHT_GPUI_HOME_MOTION_COLOR").is_some() {
                    anyhow::ensure!(poses.iter().any(|pose|pose["color"].as_str().is_some_and(|color|color!="#ffe3a1ff"&&color!="#bcecffff")),"motion screenshots missed intermediate authored color; inspect saved frame timings");
                }
            }
            let state=rt.app().playback().snapshot();
            anyhow::ensure!(state.clock.state!=twilight_core::playback::PlaybackTransportState::Playing,"outside release played");
            let final_queue=state.window.unwrap().queue;anyhow::ensure!(final_queue.id==queue.id&&final_queue.total==12,"Home pointer changed queue");
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"records":records,"motionOnly":motion_only,"checks":{"seek":(!motion_only).then_some(seek),"outsideReleaseNoPlayback":true,"sameQueue":true,"reopened":!motion_only,"uninstalled":!motion_only},"output":"bridge-pcm","hidden":true}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=capture(h,&out,"failure-home-transport",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
