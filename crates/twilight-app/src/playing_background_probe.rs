//! Source-matched fluid canvas, scrim and accent observations in a hidden native window.
use super::home_shortcuts_probe::resize;
use super::*;
use appearance_controller::Event;
use serde_json::Value;
use twilight_core::PlaybackOrderMode;
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

async fn tone(h: H, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| {
        push_event(
            &app.event_queue,
            AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                AppearanceSettingsCommand::SetThemeMode(value.into()),
            )),
        )
    })?;
    for _ in 0..6 {
        frame(h, cx).await?;
    }
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        anyhow::ensure!(
            cx.global::<ActiveThemeState>().tone.as_str() == value,
            "theme did not propagate"
        );
        window.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: gpui::point(px(20.), px(130.)),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}

fn capture(
    h: H,
    out: &Path,
    name: &str,
    diagnostic: Option<&str>,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        window.refresh();
        window.draw(cx).clear(cx);
        window
            .render_to_image()?
            .save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    let value=h.update(cx,|app,window,cx| {
        let playback=app.runtime.as_ref().unwrap().app().playback().snapshot();
        let page=app.playing_music.read(cx);
        let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
        json!({"name":name,"diagnostic":diagnostic,"viewport":[window.viewport_size().width.as_f32(),window.viewport_size().height.as_f32()],
            "theme":cx.global::<ActiveThemeState>().tone,"clock":playback.clock,
            "occurrence":playback.window.as_ref().and_then(|w|w.current.as_ref()).map(|c|&c.entry_id),
            "playingPage":app.shared.lock().unwrap().playing_page_open,"backdrop":page.stage.backdrop,
            "overlay":audit.values.get("playing-fluid-overlay").and_then(|s|serde_json::from_str::<Value>(s).ok()),
            "fluid":audit.values.get("playing-fluid-state").and_then(|s|serde_json::from_str::<Value>(s).ok()),
            "cover":page.model.cover_url,"title":page.model.track_title,"artist":page.model.track_artist,
            "backend":app.runtime.as_ref().unwrap().app().playback().native().unwrap().router.committed_config().output.as_str()})
    })?;
    anyhow::ensure!(value["backend"] == "bridge-pcm" && value["playingPage"] == true);
    anyhow::ensure!(
        value["overlay"]["accentReady"] == true,
        "accent raster missing: {name}"
    );
    anyhow::ensure!((value["clock"]["position"].as_f64().unwrap() - 67.71).abs() < 0.01);
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&value)?,
    )?;
    Ok(value)
}

async fn layers(h: H, scrim: bool, accent: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .values
            .insert(
                "playing-fluid-diagnostic-layers".into(),
                if accent {
                    "complete"
                } else if scrim {
                    "scrim"
                } else {
                    "canvas"
                }
                .into(),
            );
        app.playing_music.update(cx, |_, cx| cx.notify());
    })?;
    frame(h, cx).await
}

pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let result=async {
            rt.app().playback().set_play_mode(PlaybackOrderMode::Sequential)?;
            rt.app().playback().pause()?;rt.app().playback().set_volume(0.)?;rt.app().playback().seek(67.71)?;
            rt.app().update_settings(|s| s.now_playing_background = twilight_core::NowPlayingBackground::Fluid)?;
            h.update(cx,|app,_,cx| {
                app.hydrate_appearance_from_runtime(cx);
                app.set_active_tool(None,cx);
                if app.shell.read(cx).model.menu_open {push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu));}
            })?;
            tone(h,"pureWhite",cx).await?;resize(h,1264,727,cx).await?;
            let before=rt.app().settings().snapshot();
            click(h,"pb-cover",cx)?;
            for _ in 0..8 {frame(h,cx).await?;}
            let mut records=Vec::new();
            for (value,name) in [("pureWhite","light"),("dark","dark")] {
                tone(h,value,cx).await?;
                records.push(capture(h,&out,&format!("{name}-wide"),None,cx)?);
                layers(h,true,false,cx).await?;
                records.push(capture(h,&out,&format!("{name}-without-accent"),Some("accent hidden for diagnosis"),cx)?);
                layers(h,false,false,cx).await?;
                records.push(capture(h,&out,&format!("{name}-canvas-composite"),Some("scrim and accent hidden for diagnosis"),cx)?);
                layers(h,true,true,cx).await?;
                records.push(capture(h,&out,&format!("{name}-restored"),None,cx)?);
            }
            resize(h,600,900,cx).await?;
            tone(h,"pureWhite",cx).await?;tone(h,"dark",cx).await?;tone(h,"pureWhite",cx).await?;
            records.push(capture(h,&out,"light-600-tone-refreshed",None,cx)?);
            tone(h,"dark",cx).await?;records.push(capture(h,&out,"dark-600",None,cx)?);
            tone(h,"pureWhite",cx).await?;
            let after=rt.app().settings().snapshot();
            anyhow::ensure!(before.theme==after.theme&&before.app_background==after.app_background);
            anyhow::ensure!(records.iter().all(|r|r["occurrence"]==records[0]["occurrence"]),"background changes replaced playback occurrence");
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"hidden":true,"physicalAudio":false,
                "source":"playing-background-20261129/reference-r2","checks":{"stateCount":10,"sameOccurrence":true,"retainedPosition":67.71,
                "appearanceRestored":true,"diagnosticLayersRestored":true}}))?)?;
            cx.update_window(h.into(),|_,window,_|window.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=capture(h,&out,"failure-playing-background",None,cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
