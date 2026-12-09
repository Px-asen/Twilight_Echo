//! Actual playing-page chrome, metadata and surrounding standard bar.
//! The runtime uses an isolated profile and memory PCM; input stays in its hidden HWND.
use super::home_shortcuts_probe::{move_to, resize};
use super::*;
use appearance_controller::Event;
use serde_json::Value;
use twilight_core::{PlaybackOrderMode, playback::PlaybackTransportState};
use twilight_theme::{AppBackgroundPage, AppBackgroundSettings, BackgroundTextTone};
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;
#[path = "playing_shadow_probe.rs"]
mod shadow_probe;
#[path = "playing_metadata_probe.rs"]
mod metadata_probe;
#[path = "playing_browse_probe.rs"]
mod browse_probe;

fn relevant(id: &str) -> bool {
    id.starts_with("playing-")
        || id.starts_with("pm-")
        || id.starts_with("tb-")
        || id.starts_with("pb-")
}

fn clear_pointer(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: gpui::point(px(20.), px(130.)),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

fn click_back(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let bounds = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get("tb-back")
            .and_then(|items| items.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing caption back button"))?;
        let p = gpui::point(
            px(bounds[0] + bounds[2] / 2.),
            px(bounds[1] + bounds[3] / 2.),
        );
        anyhow::ensure!(
            p.x >= px(0.)
                && p.x < w.viewport_size().width
                && p.y >= px(0.)
                && p.y < w.viewport_size().height,
            "caption back button is outside the client: {bounds:?}"
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx, |app, w, cx| {
        let rt = app.runtime.as_ref().unwrap();
        let playback = rt.app().playback().snapshot();
        let page = app.playing_music.read(cx);
        let shell = app.shell.read(cx);
        let theme = cx.global::<ActiveThemeState>();
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let bytes = |c: gpui::Hsla| { let c: gpui::Rgba = c.into(); [c.r,c.g,c.b,c.a].map(|v| (255.*v).round() as u8) };
        json!({"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],
            "playingPage":app.shared.lock().unwrap().playing_page_open,"activePage":shell.model.active_page_id,
            "theme":theme.tone,"bar":shell.model.playback,"clock":playback.clock,
            "occurrence":playback.window.as_ref().and_then(|q|q.current.as_ref()).map(|e|&e.entry_id),
            "stage":{"title":page.model.track_title,"artist":page.model.track_artist,"album":page.model.track_album,
                "cover":page.model.cover_url,"lyricCount":page.model.lines.len(),"readState":format!("{:?}",page.stage.lyrics),
                "backdrop":page.stage.backdrop,"customInk":page.stage.page_background_ink.map(|(text,muted)|json!({"text":bytes(text),"muted":bytes(muted)}))},
            "titlebar":audit.values.get("titlebar-colors").and_then(|v|serde_json::from_str::<Value>(v).ok()),
            "barColors":audit.values.get("standard-bar-colors").and_then(|v|serde_json::from_str::<Value>(v).ok()),
            "textLayout":audit.values.get("playing-title-text-layout").and_then(|v|serde_json::from_str::<Value>(v).ok()),
            "geometry":shell.resolve_geometry_with_theme(Some(theme)).player_bar,
            "marks":audit.elements.iter().filter(|(id,_)|relevant(id)).collect::<std::collections::BTreeMap<_,_>>(),
            "backend":rt.app().playback().native().unwrap().router.committed_config().output.as_str()})
    }).map_err(Into::into)
}

fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .retain(|id, _| !relevant(id));
        w.refresh();
        w.draw(cx).clear(cx);
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    let mut value = state(h, cx)?;
    value["name"] = json!(name);
    anyhow::ensure!(value["backend"] == "bridge-pcm", "audio route changed");
    anyhow::ensure!(
        (value["clock"]["position"].as_f64().unwrap_or(-1.) - 67.71).abs() < 0.01,
        "paused position changed"
    );
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&value)?,
    )?;
    Ok(value)
}

async fn wait_for(h: H, key: &str, expected: Value, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..24 {
        frame(h, cx).await?;
        if state(h, cx)?.pointer(key) == Some(&expected) {
            return Ok(());
        }
    }
    anyhow::bail!("{key} did not become {expected}: {}", state(h, cx)?)
}

async fn tone(h: H, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| {
        push_event(
            &app.event_queue,
            AppEvent::AppearanceDomainEvent(Event::SettingsCommand(
                AppearanceSettingsCommand::SetThemeMode(value.into()),
            )),
        )
    })?;
    wait_for(h, "/theme", json!(value), cx).await?;
    frame(h, cx).await
}

async fn background(
    h: H,
    rt: &Arc<TwilightRuntime>,
    value: AppBackgroundSettings,
    custom: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    rt.app().update_settings(|s| s.app_background = value)?;
    h.update(cx, |app, _, cx| {
        app.hydrate_appearance_from_runtime(cx);
        app.sync_shell_chrome(cx);
        cx.notify();
    })?;
    for _ in 0..24 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| {
            app.playing_music
                .read(cx)
                .stage
                .page_background_ink
                .is_some()
                == custom
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("custom player background did not propagate")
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
            rt.app().playback().pause()?;
            rt.app().playback().set_volume(0.)?;
            rt.app().playback().seek(67.71)?;
            h.update(cx,|app,_,cx| {
                app.set_active_tool(None,cx);
                if app.shell.read(cx).model.menu_open {push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu));}
            })?;
            tone(h,"pureWhite",cx).await?;
            resize(h,1264,727,cx).await?;
            let settings=rt.app().settings().snapshot();
            let initial=state(h,cx)?;
            anyhow::ensure!(initial["bar"]["track_id"]=="a1" && initial["bar"]["duration_sec"]==183.);
            click(h,"pb-cover",cx)?;
            wait_for(h,"/playingPage",json!(true),cx).await?;
            wait_for(h,"/stage/readState",json!("Ready"),cx).await?;
            for _ in 0..5 {frame(h,cx).await?;}
            if std::env::var_os("TWILIGHT_GPUI_PLAYING_BROWSE").is_some() {
                browse_probe::run(h,&rt,cx,&out).await?;
                cx.update_window(h.into(),|_,w,_|w.remove_window())?;
                rt.app().prepare_shutdown()?;
                return Ok(());
            }
            if std::env::var_os("TWILIGHT_GPUI_PLAYING_METADATA").is_some() {
                metadata_probe::run(h,cx,&out).await?;
                cx.update_window(h.into(),|_,w,_|w.remove_window())?;
                rt.app().prepare_shutdown()?;
                return Ok(());
            }
            clear_pointer(h,cx)?; frame(h,cx).await?;
            let mut records=vec![capture(h,&out,"light-wide",cx)?];
            anyhow::ensure!(records[0]["stage"]["lyricCount"]==0,"single cover needs a confirmed empty lyric read");
            move_to(h,Some("tb-back"),cx)?; frame(h,cx).await?;
            records.push(capture(h,&out,"back-hover",cx)?);
            tone(h,"dark",cx).await?;clear_pointer(h,cx)?;frame(h,cx).await?;
            records.push(capture(h,&out,"dark-wide",cx)?);
            tone(h,"pureWhite",cx).await?;
            for (width,name) in [(760,"light-760"),(600,"light-600")] {
                resize(h,width,900,cx).await?;clear_pointer(h,cx)?;frame(h,cx).await?;
                records.push(capture(h,&out,name,cx)?);
            }
            // The source's paused resize capture remains corrupted. A normal
            // tone refresh gives a stable, user-reachable 600px reference; retain both.
            tone(h,"dark",cx).await?;tone(h,"pureWhite",cx).await?;
            for _ in 0..5 {frame(h,cx).await?;}
            records.push(capture(h,&out,"light-600-tone-refreshed",cx)?);
            tone(h,"dark",cx).await?;clear_pointer(h,cx)?;frame(h,cx).await?;
            records.push(capture(h,&out,"dark-600",cx)?);
            tone(h,"pureWhite",cx).await?;resize(h,1264,727,cx).await?;
            let mut custom=settings.app_background.clone();
            let page=custom.pages.get_mut(&AppBackgroundPage::Player).unwrap();
            page.inherit=false;page.base.customized=Some(true);
            page.base.kind=twilight_theme::AppBackgroundKind::Color;
            page.base.light="#f2eadc".into();page.base.dark="#f2eadc".into();
            let effects=page.base.effects.get_or_insert_with(Default::default);
            effects.light.text_tone=BackgroundTextTone::Dark;
            effects.dark.text_tone=BackgroundTextTone::Dark;
            background(h,&rt,custom,true,cx).await?;
            clear_pointer(h,cx)?;frame(h,cx).await?;
            records.push(capture(h,&out,"custom-paper",cx)?);
            background(h,&rt,settings.app_background.clone(),false,cx).await?;
            click_back(h,cx)?;
            wait_for(h,"/playingPage",json!(false),cx).await?;
            clear_pointer(h,cx)?;frame(h,cx).await?;
            let returned=capture(h,&out,"returned-home",cx)?;
            anyhow::ensure!(returned["occurrence"]==initial["occurrence"],"navigation replaced the queue occurrence");
            records.push(returned);
            let restored=rt.app().settings().snapshot();
            anyhow::ensure!(restored.app_background==settings.app_background && restored.theme==settings.theme,"appearance settings not restored");
            anyhow::ensure!(rt.app().playback().snapshot().clock.state!=PlaybackTransportState::Playing,"transport resumed unexpectedly");
            let shadow_evidence=shadow_probe::capture(&out,cx).await?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"physicalAudio":false,"records":records,
                "shadowEvidence":shadow_evidence,
                "source":"playing-chrome-20261129/reference-r3","checks":{"stateCount":9,"returnedHome":true,"retainedPosition":67.71,
                "appearanceRestored":true,"sameQueueOccurrence":true,"actualCoverAndBackInput":true,"sourceToneRefreshReplayed":true}}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;
            rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err() {let _=capture(h,&out,"failure-playing-chrome",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
