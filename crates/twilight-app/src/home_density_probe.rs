//! Saved theme library density through the actual Appearance apply and Home routes.
use super::home_shortcuts_probe::resize;
use super::*;
use appearance_controller::{Event, ThemeImportPayload};
use serde_json::Value;
use twilight_theme::{ThemeProfileV2, modes::ThemeLibraryDensity};
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

async fn event(h: H, event: AppEvent, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| push_event(&app.event_queue, event))?;
    for _ in 0..3 {
        frame(h, cx).await?;
    }
    Ok(())
}
async fn align(h: H, id: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..3 {
        cx.update_window(h.into(), |_, w, cx| {
            let delta = if let Some(id) = id {
                let y = cx
                    .global::<twilight_ui::audit::NativeUiAudit>()
                    .elements
                    .get(id)
                    .and_then(|v| v.first())
                    .ok_or_else(|| anyhow::anyhow!("missing {id}"))?[1];
                80. - y
            } else {
                100_000.
            };
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(w.viewport_size().width / 2., px(350.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
        frame(h, cx).await?;
    }
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: gpui::point(px(10.), px(20.)),
                ..Default::default()
            }),
            cx,
        )
    })?;
    frame(h, cx).await
}
fn capture(
    h: H,
    out: &Path,
    name: &str,
    compact: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    shot(h, out, &format!("gpui-{name}"), cx)?;
    let state = h.update(cx, |app, w, cx| {
        let theme = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| ActiveThemeState::global(cx));
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let actual = theme.runtime.modes.library.as_ref().and_then(|m|m.density) == Some(ThemeLibraryDensity::Compact);
        anyhow::ensure!(actual == compact, "density did not reach the window");
        let values = audit.values.iter().filter(|(id,_)|id.starts_with("home-recent-")||id.starts_with("home-gallery-"))
            .map(|(id,value)|(id.clone(),serde_json::from_str::<Value>(value).unwrap_or(Value::String(value.clone())))).collect::<std::collections::BTreeMap<_,_>>();
        let columns = if w.viewport_size().width.as_f32()<=760. {2} else if w.viewport_size().width.as_f32()<=1180. {4} else {7};
        if compact {
            anyhow::ensure!(values.get("home-recent-0-cover").is_some_and(|v|v["columns"]==columns), "compact recent columns: {values:?}");
        }
        Ok(json!({"name":name,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"compact":actual,"sidebar":app.shell.read(cx).model.menu_open,
            "elements":audit.elements.iter().filter(|(id,_)|id.starts_with("home-")||id.as_str()=="appearance-local-home-card").collect::<std::collections::BTreeMap<_,_>>(),"values":values}))
    })??;
    fs::write(
        out.join(format!("native-{name}.json")),
        serde_json::to_vec_pretty(&state)?,
    )?;
    Ok(state)
}
fn queue(rt: &TwilightRuntime) -> anyhow::Result<Value> {
    let q = rt
        .app()
        .playback()
        .snapshot()
        .window
        .ok_or_else(|| anyhow::anyhow!("missing queue"))?
        .queue;
    let p = twilight_core::twilight_db::queue::read_queue_page(rt.app().db(), &q.id, 0, 100)?;
    Ok(json!({"ids":p.items.into_iter().map(|r|r.track_id).collect::<Vec<_>>(),"index":q.index}))
}
pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move|cx|{
        let result=async {
            let profile:ThemeProfileV2=serde_json::from_slice(&fs::read(std::env::var("TWILIGHT_GPUI_HOME_DENSITY_PROFILE")?)?)?;
            resize(h,1264,900,cx).await?;
            h.update(cx,|app,_,cx|{app.shared.lock().unwrap().draft_bar.update(cx,|v,_|v.reload());app.set_active_tool(Some(TitleBarTool::Appearance),cx);})?;
            frame(h,cx).await?;
            event(h,AppEvent::AppearanceDomainEvent(Event::ThemeImported(Ok(ThemeImportPayload::UserArchive{profile,assets:vec![]}))),cx).await?;
            event(h,AppEvent::AppearanceSave,cx).await?;
            let stored:Value=serde_json::from_slice(&fs::read(rt.app().paths().data_dir.join("theme-library.json"))?)?;
            event(h,AppEvent::Shell(ShellAction::SelectPage("local-home".into())),cx).await?;
            if h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)? {event(h,AppEvent::Shell(ShellAction::ToggleMenu),cx).await?;}
            let mut records=Vec::new();
            let restore_only=std::env::var_os("TWILIGHT_GPUI_HOME_DENSITY_RESTORE_ONLY").is_some();
            let (mut recent,mut album)=(Value::Null,Value::Null);
            if !restore_only {
            for (tone,width) in [("pureWhite",1264),("dark",1264),("pureWhite",1180),("pureWhite",760),("pureWhite",600)] {
                event(h,AppEvent::AppearanceDomainEvent(Event::SettingsCommand(AppearanceSettingsCommand::SetThemeMode(tone.into()))),cx).await?;
                resize(h,width,900,cx).await?;
                for (part,id) in [("top",None),("recent",Some("home-recent-section")),("albums",Some("home-gallery-all"))] {
                    align(h,id,cx).await?;
                    records.push(capture(h,&out,&format!("{tone}-{width}-{part}"),true,cx)?);
                }
            }
            resize(h,1264,900,cx).await?;
            event(h,AppEvent::Shell(ShellAction::ToggleMenu),cx).await?;
            for (part,id) in [("recent","home-recent-section"),("albums","home-gallery-all")] {
                align(h,Some(id),cx).await?;records.push(capture(h,&out,&format!("sidebar-{part}"),true,cx)?);
            }
            align(h,Some("home-recent-section"),cx).await?;click(h,"home-recent-1",cx)?;frame(h,cx).await?;
            recent=queue(&rt)?;
            anyhow::ensure!(recent["index"]==10 && recent["ids"]==json!((1..=12).map(|i|format!("a{i}")).collect::<Vec<_>>()),"compact recent query: {recent}");
            align(h,Some("home-gallery-all"),cx).await?;click(h,"home-gallery-0",cx)?;frame(h,cx).await?;
            album=queue(&rt)?;
            anyhow::ensure!(album["ids"]==json!(["a1","a2","a5","a8","a11"]),"compact album query: {album}");
            }
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frame(h,cx).await?;
            event(h,AppEvent::AppearanceDomainEvent(Event::SelectSource("preset:builtin:twilight-echo-default".into())),cx).await?;
            event(h,AppEvent::AppearanceSave,cx).await?;
            event(h,AppEvent::Shell(ShellAction::SelectPage("local-home".into())),cx).await?;
            if h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)? {event(h,AppEvent::Shell(ShellAction::ToggleMenu),cx).await?;}
            for (part,id) in [("recent","home-recent-section"),("albums","home-gallery-all")] {
                align(h,Some(id),cx).await?;records.push(capture(h,&out,&format!("restored-{part}"),false,cx)?);
            }
            let restored:Value=serde_json::from_slice(&fs::read(rt.app().paths().data_dir.join("theme-library.json"))?)?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"restoreOnly":restore_only,"records":records,"recentQueue":recent,"albumQueue":album,"stored":stored,"restored":restored}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=shot(h,&out,"failure-home-density",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
