//! Saved original Workshop CSS applied to the real native playing page.
use super::home_shortcuts_probe::resize;
use super::*;
use appearance_controller::Event;
use serde_json::Value;
use twilight_core::PlaybackOrderMode;
use twilight_theme::WorkshopProject;
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

pub(super) async fn frames(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..4 {
        frame(h, cx).await?;
    }
    Ok(())
}
pub(super) async fn event(h: H, event: Event, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| {
        push_event(&app.event_queue, AppEvent::AppearanceDomainEvent(event))
    })?;
    frames(h, cx).await
}
pub(super) async fn tone(h: H, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    event(
        h,
        Event::SettingsCommand(AppearanceSettingsCommand::SetThemeMode(value.into())),
        cx,
    )
    .await?;
    for _ in 0..3 {
        frame(h, cx).await?;
    }
    Ok(())
}
pub(super) fn move_to(h: H, id: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        let position = if let Some(id) = id {
            let b = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|v| v.first())
                .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
            gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.))
        } else {
            gpui::point(px(20.), px(130.))
        };
        window.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn capture(h: H, out: &Path, name: &str, key: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        window.refresh();
        window.draw(cx).clear(cx);
        window
            .render_to_image()?
            .save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    let value=h.update(cx,|app,window,cx|{
        let audit=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let prefix=format!("window:{:?}:",window.window_handle().window_id());
        let styles=audit.iter().filter_map(|(name,style)|name.strip_prefix(&prefix).map(|name|(name.to_owned(),json!({"properties":style.properties,"fontPx":style.font_px,"unsupported":style.patch.unsupported_values})))).collect::<std::collections::BTreeMap<_,_>>();
        let page=app.playing_music.read(cx);let ui=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let snapshot=app.runtime.as_ref().unwrap().app().playback().snapshot();
        json!({"name":name,"projectKey":key,"viewport":[window.viewport_size().width.as_f32(),window.viewport_size().height.as_f32()],"theme":cx.global::<ActiveThemeState>().tone,
            "styles":styles,"marks":ui.elements.iter().filter(|(id,_)|id.starts_with("playing-")||id.starts_with("pm-")||id.starts_with("vis-")).collect::<std::collections::BTreeMap<_,_>>(),
            "values":ui.values.iter().filter(|(id,_)|id.starts_with("playing-")||id.starts_with("pm-")).collect::<std::collections::BTreeMap<_,_>>(),
            "playingPage":app.shared.lock().unwrap().playing_page_open,"visualizer":page.model.visualizer_open,"clock":snapshot.clock,"occurrence":snapshot.window.as_ref().and_then(|w|w.current.as_ref()).map(|c|&c.entry_id),
            "backend":app.runtime.as_ref().unwrap().app().playback().native().unwrap().router.committed_config().output.as_str()})
    })?;
    anyhow::ensure!(value["playingPage"]==true&&value["backend"]=="bridge-pcm"&&(value["clock"]["position"].as_f64().unwrap()-67.71).abs()<0.01,"playing CSS changed playback: {value}");
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&value)?,
    )?;
    Ok(value)
}
pub(super) async fn apply(
    h: H,
    rt: &TwilightRuntime,
    project: WorkshopProject,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let css = project.css.clone();
    h.update(cx, |app, _, cx| {
        app.set_active_tool(Some(TitleBarTool::Appearance), cx);
        app.shared
            .lock()
            .unwrap()
            .draft_bar
            .update(cx, |bar, _| bar.reload());
    })?;
    frames(h, cx).await?;
    event(h, Event::WorkshopImported(Ok(project)), cx).await?;
    let generation = h.update(cx, |app, _, _| {
        app.appearance_domain.workshop_save_generation
    })?;
    event(h, Event::WorkshopSaveDraft(generation), cx).await?;
    let adopted = h.update(cx, |app, _, _| {
        app.shared
            .lock()
            .unwrap()
            .appearance_workspace
            .workshop
            .project
            .clone()
    })?;
    let stored: WorkshopProject = serde_json::from_slice(&fs::read(
        rt.app()
            .paths()
            .data_dir
            .join("theme-workshop/projects")
            .join(format!("{}.json", adopted.id)),
    )?)?;
    anyhow::ensure!(stored.css == css, "saved playing CSS differs");
    event(h, Event::WorkshopApply, cx).await?;
    h.update(cx, |app, _, cx| {
        app.set_active_tool(None, cx);
        if app.shell.read(cx).model.menu_open {
            push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu));
        }
    })?;
    frames(h, cx).await?;
    if !h.update(cx, |app, _, _| app.shared.lock().unwrap().playing_page_open)? {
        click(h, "pb-cover", cx)?;
        frames(h, cx).await?;
    }
    Ok(())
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
            let fixture:Value=serde_json::from_slice(&fs::read(PathBuf::from(std::env::var("TWILIGHT_GPUI_PLAYING_CSS_CASES")?))?)?;
            let cases=fixture["records"].as_array().ok_or_else(||anyhow::anyhow!("source playing CSS cases missing"))?;
            let focus_only=std::env::var("TWILIGHT_GPUI_PLAYING_CSS_SUBSET").ok().is_some_and(|s|s=="focus");
            rt.app().playback().set_play_mode(PlaybackOrderMode::Sequential)?;rt.app().playback().pause()?;rt.app().playback().set_volume(0.)?;rt.app().playback().seek(67.71)?;
            resize(h,1264,727,cx).await?;tone(h,"pureWhite",cx).await?;
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
            action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx).await?;
            let mut records=Vec::new();let mut current=String::new();
            for item in cases {
                let name=item["name"].as_str().unwrap();let key=item["projectKey"].as_str().unwrap();
                if focus_only && name!="control-focus" {continue;}
                if current!=key {apply(h,&rt,serde_json::from_value(fixture["projects"][key].clone())?,cx).await?;current=key.into();}
                match name {
                    "artist-hover"=>move_to(h,Some("playing-artist-0"),cx)?,
                    "control-hover"|"control-hover-600"=>move_to(h,Some("pm-vis-btn"),cx)?,
                    "control-focus"=>{
                        move_to(h,None,cx)?;
                        cx.update_window(h.into(),|_,window,cx|window.blur(cx))?;
                        frame(h,cx).await?;
                        // Process-local Tab traversal exercises the real control.
                        for _ in 0..40 {super::super::lyrics_settings_probe::key(h,"tab",cx)?;frame(h,cx).await?;
                            let focused=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("playing-css-control-pm-vis-btn").is_some_and(|s|s.contains("\"focused\":true")));
                            if focused{break;}
                        }
                    },
                    "authored-dark"=>tone(h,"dark",cx).await?,
                    "local-variables"=>tone(h,"pureWhite",cx).await?,
                    "authored-600"=>{resize(h,600,900,cx).await?;tone(h,"dark",cx).await?;tone(h,"pureWhite",cx).await?;},
                    "restored"=>{resize(h,1264,727,cx).await?;tone(h,"dark",cx).await?;tone(h,"pureWhite",cx).await?;},
                    "visualizer-open"=>{click(h,"pm-vis-btn",cx)?;},
                    "visualizer-returned"=>{click(h,"vis-close",cx)?;},
                    _=>{}
                }
                if !matches!(name,"artist-hover"|"control-hover"|"control-hover-600"|"control-focus") {move_to(h,None,cx)?;cx.update_window(h.into(),|_,window,cx|window.blur(cx))?;}
                frames(h,cx).await?;
                let record=capture(h,&out,name,key,cx)?;
                anyhow::ensure!(record["visualizer"]==(name=="visualizer-open"),"visualizer state {name}");
                if name=="control-focus" {
                    let focus:Value=serde_json::from_str(record["values"]["playing-css-control-pm-vis-btn"].as_str().ok_or_else(||anyhow::anyhow!("missing focus readback"))?)?;
                    anyhow::ensure!(focus["focused"]==true&&focus["focusVisible"]==true,"keyboard focus did not reach visualizer: {focus}");
                }
                records.push(record);
            }
            anyhow::ensure!(records.iter().all(|r|r["occurrence"]==records[0]["occurrence"]),"CSS replaced occurrence");
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
            let reopened=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.css.clone())?;
            anyhow::ensure!(reopened==fixture["projects"][&current]["css"].as_str().unwrap());
            event(h,Event::WorkshopUninstall,cx).await?;
            h.update(cx,|app,_,cx|app.set_active_tool(None,cx))?;frames(h,cx).await?;
            anyhow::ensure!(cx.update(|cx|cx.global::<ActiveThemeState>().workshop_runtime.is_none()),"uninstall retained playing CSS");
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"hidden":true,"physicalAudio":false,"completed":true,"subset":if focus_only{"focus"}else{"all"},"checks":{"savedReadback":true,"applied":true,"reopened":true,"uninstalled":true,"sameOccurrence":true,"retainedPosition":67.71,"stateCount":records.len()}}))?)?;
            cx.update_window(h.into(),|_,window,_|window.remove_window())?;rt.app().prepare_shutdown()?;Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=capture(h,&out,"failure-playing-css","failure",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
