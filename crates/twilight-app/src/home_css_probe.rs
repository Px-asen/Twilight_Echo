//! Saved original LocalDashboard author styles through real preview and Apply.
use super::*;
use appearance_controller::Event;
use twilight_theme::{ThemeTone, WorkshopProject, WorkshopSurface};
use twilight_ui::workspaces::appearance_workspace::{AppearancePartId, WorkshopPreviewState};

type F<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + 'a>>;
fn event(h: H, value: Event, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(action(h, AppEvent::AppearanceDomainEvent(value), cx))
}
fn stable(h: H, width: u16, cx: &mut AsyncApp) -> F<'_> {
    Box::pin(async move {
        for _ in 0..50 {
            frame(h, cx).await?;
            if h.update(cx, |_, _, cx| {
                cx.global::<twilight_ui::audit::NativeUiAudit>()
                    .elements
                    .get("appearance-native-viewport")
                    .and_then(|v| v.first())
                    .is_some_and(|v| v[0] == width as f32 && v[1] == 760.)
            })? {
                frame(h, cx).await?;
                return Ok(());
            }
        }
        anyhow::bail!("home CSS preview did not settle at {width}")
    })
}
fn styles(cx: &App, window: Option<&Window>) -> serde_json::Value {
    let audit = cx
        .global::<twilight_ui::native_style_scope::NativeStyleAudit>()
        .0
        .lock();
    let names = [
        "home.dashboard-wrapper",
        "home-inner",
        "masthead",
        "masthead-copy",
        "masthead-kicker",
        "masthead-title",
        "feature-card",
        "hero-inner",
        "hero-copy",
        "hero-eyebrow",
        "hero-track-info",
        "hero-title",
        "hero-artist",
        "hero-meta",
        "hero-album",
        "hero-audio-meta",
        "hero-actions",
        "transport-play",
        "transport-play-label",
        "hero-secondary",
        "empty-stage",
        "empty-badge",
        "empty-title",
        "empty-cta",
        "empty-cta-content",
        "empty-chips",
    ];
    serde_json::Value::Object(names.into_iter().filter_map(|name| {
        let key=if name=="transport-play" {"transport-button.transport-play.is-labelled"}else{name};
        let style=if let Some(window)=window {
            audit.get(&format!("window:{:?}:{key}",window.window_handle().window_id()))
        }else{
            audit.get(&format!("{key}.appearance-reference-masked")).or_else(||audit.get(key))
        };
        style.map(|s|(name.into(),json!({"properties":s.properties,"font":s.font_px,"patchColor":format!("{:?}",s.patch.color),"contentSize":s.content_size.map(|v|[v.width,v.height])})))
    }).collect())
}
fn control_state(h: H, classes: &str, cx: &mut AsyncApp) -> anyhow::Result<serde_json::Value> {
    h.update(cx, |_, _, cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .values
            .get(&format!("home-control-{classes}"))
            .and_then(|v| serde_json::from_str(v).ok())
            .unwrap_or(serde_json::Value::Null)
    })
    .map_err(Into::into)
}
async fn focus_control(h: H, classes: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..90 {
        super::super::lyrics_settings_probe::key(h, "tab", cx)?;
        cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        if control_state(h, classes, cx)?["focused"] == true {
            return Ok(());
        }
    }
    let focus=h.update(cx,|_,w,cx|format!("{:?}",w.focused(cx)))?;
    anyhow::bail!("home control not keyboard reachable: {classes}, window={focus}, state={}",control_state(h,classes,cx)?)
}
async fn control_actions(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<serde_json::Value> {
    use super::super::lyrics_settings_probe::key;
    library_css_probe::safe(rt)?;
    home_shortcuts_probe::move_to(h, Some("home-hero-shuffle-bounds"), cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        control_state(h, "hero-secondary", cx)?["hovered"] == true,
        "shuffle hover missing"
    );
    shot(h, out, "controls-hover", cx)?;
    home_shortcuts_probe::move_to(h, None, cx)?;
    focus_control(h, "transport-button.transport-play.is-labelled", cx).await?;
    frame(h, cx).await?;
    let play_focus=control_state(h,"transport-button.transport-play.is-labelled",cx)?;
    anyhow::ensure!(play_focus["focused"]==true && play_focus["focusVisible"]==true,"play focus lost after redraw: {play_focus}");
    shot(h, out, "controls-keyboard-focus", cx)?;
    key(h, "enter", cx)?;
    for _ in 0..20 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| {
            app.local_pages.read(cx).model.playback.is_playing
        })? {
            break;
        }
    }
    anyhow::ensure!(
        h.update(cx, |app, _, cx| app
            .local_pages
            .read(cx)
            .model
            .playback
            .is_playing)?,
        "Enter did not play"
    );
    library_css_probe::safe(rt)?;
    key(h, "space", cx)?;
    for _ in 0..20 {
        frame(h, cx).await?;
        if !h.update(cx, |app, _, cx| {
            app.local_pages.read(cx).model.playback.is_playing
        })? {
            break;
        }
    }
    anyhow::ensure!(
        !h.update(cx, |app, _, cx| app
            .local_pages
            .read(cx)
            .model
            .playback
            .is_playing)?,
        "Space did not pause exactly once"
    );
    focus_control(h, "hero-secondary", cx).await?;
    let previous_queue=rt.app().playback().snapshot().window.as_ref().map(|w|w.queue.id.clone());
    key(h, "enter", cx)?;
    for _ in 0..20 {
        frame(h, cx).await?;
        if rt
            .app()
            .playback()
            .snapshot()
            .window
            .as_ref()
            .is_some_and(|w| w.queue.total == 12 && previous_queue.as_ref()!=Some(&w.queue.id))
        {
            break;
        }
    }
    let q = rt
        .app()
        .playback()
        .snapshot()
        .window
        .ok_or_else(|| anyhow::anyhow!("shuffle queue absent"))?;
    anyhow::ensure!(previous_queue.as_ref()!=Some(&q.queue.id),"shuffle key did not create a new library queue");
    let ids =
        twilight_core::twilight_db::queue::read_queue_page(rt.app().db(), &q.queue.id, 0, 20)?
            .items
            .into_iter()
            .map(|r| r.track_id)
            .collect::<Vec<_>>();
    let mut actual = ids.clone();
    actual.sort();
    let mut expected = (1..=12).map(|i| format!("a{i}")).collect::<Vec<_>>();
    expected.sort();
    anyhow::ensure!(actual == expected, "shuffle lost library members: {ids:?}");
    library_css_probe::safe(rt)?;
    rt.app().playback().pause()?;
    frame(h, cx).await?;
    shot(h, out, "controls-shuffled", cx)?;
    // Only the isolated fixture catalog is cleared to exercise the real empty page.
    rt.app().playback().stop()?;
    h.update(cx, |app, _, _| {
        push_event(&app.event_queue, AppEvent::GeneralSettings(
            GeneralSettingsCommand::HomeMode("local".into()),
        ));
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        rt.app().settings().snapshot().home_page_mode == twilight_core::HomePageMode::Local
            && h.update(cx, |app, _, cx| app.local_pages.read(cx).model.home_page_mode
                == twilight_core::HomePageMode::Local)?,
        "local home setting did not reach the rendered model"
    );
    twilight_core::twilight_db::library::remove_tracks(rt.app().db(), &expected)?;
    h.update(cx, |app, _, _| {
        push_event(
            &app.event_queue,
            AppEvent::Shell(ShellAction::SelectPage("local-home".into())),
        )
    })?;
    for _ in 0..20 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| {
            app.local_pages.read(cx).model.total_library_tracks == 0
        })? {
            break;
        }
    }
    anyhow::ensure!(
        h.update(cx, |app, _, cx| app
            .local_pages
            .read(cx)
            .model
            .total_library_tracks
            == 0)?,
        "isolated empty home not refreshed"
    );
    focus_control(h, "empty-cta", cx).await?;
    frame(h, cx).await?;
    let empty_focus=control_state(h,"empty-cta",cx)?;
    anyhow::ensure!(empty_focus["focused"]==true && empty_focus["focusVisible"]==true,"empty focus lost after redraw: {empty_focus}");
    shot(h, out, "controls-empty-focus", cx)?;
    key(h, "enter", cx)?;
    frame(h, cx).await?;
    let section = h.update(cx, |app, _, _| {
        format!(
            "{:?}",
            app.shared.lock().unwrap().settings_workspace.active_section
        )
    })?;
    anyhow::ensure!(
        section == "Library",
        "empty CTA wrong settings section: {section}"
    );
    shot(h, out, "controls-import-settings", cx)?;
    Ok(
        json!({"hover":true,"keyboardFocus":true,"playFocus":play_focus,"emptyFocus":empty_focus,"enterPlay":true,"spacePause":true,"shuffleAll":true,"queueIds":ids,"emptyKeyboardImport":true,"settingsSection":section,"output":"bridge-pcm"}),
    )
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
            if std::env::var_os("TWILIGHT_GPUI_HOME_CSS_ACTIONS_ONLY").is_some() {
                h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::SelectPage("local-home".into()))))?;
                for _ in 0..4 {frame(h,cx).await?;}
                if h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)? {
                    h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu)))?;
                    frame(h,cx).await?;
                }
                let actions=control_actions(h,&rt,&out,cx).await?;
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"actionsOnly":true,"actions":actions,"completed":true}))?)?;
                cx.update_window(h.into(),|_,w,_|w.remove_window())?;
                rt.app().prepare_shutdown()?;
                return Ok::<_,anyhow::Error>(());
            }
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_HOME_CSS_CASES")?);
            let cases:serde_json::Value=serde_json::from_slice(&fs::read(&input)?)?;
            let cases=cases.as_array().ok_or_else(||anyhow::anyhow!("missing home cases"))?;
            let controls=cases.iter().any(|v|v["state"]=="empty");
            h.update(cx,|app,_,cx|{app.shared.lock().unwrap().draft_bar.update(cx,|v,_|v.reload());app.set_active_tool(Some(TitleBarTool::Appearance),cx);})?;
            home_shortcuts_probe::resize(h,1264,727,cx).await?;
            action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx).await?;
            let mut records=Vec::new();
            for item in cases.iter().filter(|_|std::env::var_os("TWILIGHT_GPUI_HOME_CSS_PRODUCTION_ONLY").is_none()) {
                let name=item["name"].as_str().unwrap();let width=item["width"].as_u64().unwrap() as u16;
                let project:WorkshopProject=serde_json::from_value(item["project"].clone())?;
                event(h,Event::WorkshopImported(Ok(project.clone())),cx).await?;
                action(h,AppEvent::AppearanceTone(ThemeTone::PureWhite),cx).await?;
                event(h,Event::WorkshopSelectSurface(WorkshopSurface::LocalHome),cx).await?;
                event(h,Event::WorkshopPreviewState(if item["state"]=="empty" {WorkshopPreviewState::Empty}else{WorkshopPreviewState::Normal}),cx).await?;
                event(h,Event::WorkshopTool(None),cx).await?;
                event(h,Event::WorkshopCanvasEditing(true),cx).await?;
                action(h,AppEvent::AppearancePart(AppearancePartId::Overview),cx).await?;
                event(h,Event::WorkshopWidth(width),cx).await?;stable(h,width,cx).await?;
                let generation=h.update(cx,|app,_,_|app.appearance_domain.workshop_save_generation)?;
                event(h,Event::WorkshopSaveDraft(generation),cx).await?;
                let adopted=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.clone())?;
                let stored:WorkshopProject=serde_json::from_slice(&fs::read(rt.app().paths().data_dir.join("theme-workshop/projects").join(format!("{}.json",adopted.id)))?)?;
                anyhow::ensure!(stored.css==project.css,"{name}: saved CSS differs");
                shot(h,&out,name,cx)?;
                let computed=cx.update(|cx|styles(cx,None));
                let geometry=cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("home-css-preview-geometry").and_then(|v|serde_json::from_str::<serde_json::Value>(v).ok()));
                records.push(json!({"name":name,"source":item["computed"],"computed":computed,"geometry":geometry,"savedReadback":true}));
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"completed":false}))?)?;
            }
            let mut production=Vec::new();
            for item in cases.iter().filter(|v| if controls {v["state"]!="empty"&&v["name"]!="variables"}else{matches!(v["name"].as_str(),Some("baseline"|"ancestor-and-tag"|"local-variable"|"type-and-spacing"|"restored"))}) {
                let name=item["name"].as_str().unwrap();
                h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
                for _ in 0..3 {frame(h,cx).await?;}
                event(h,Event::WorkshopImported(Ok(serde_json::from_value(item["project"].clone())?)),cx).await?;
                event(h,Event::WorkshopApply,cx).await?;
                h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::SelectPage("local-home".into()))))?;
                for _ in 0..4 {frame(h,cx).await?;}
                if h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)? {
                    h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu)))?;
                    frame(h,cx).await?;
                }
                shot(h,&out,&format!("production-{name}"),cx)?;
                production.push(h.update(cx,|_,w,cx|json!({"name":name,"computed":styles(cx,Some(w)),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"marks":cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter().filter(|(k,_)|k.starts_with("home-")||k.starts_with("fig-")||k.starts_with("appearance-local-home")).collect::<std::collections::BTreeMap<_,_>>()}))?);
            }
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            for _ in 0..3 {frame(h,cx).await?;}
            let vars=cases.iter().find(|v|v["name"]=="variables").unwrap();
            event(h,Event::WorkshopImported(Ok(serde_json::from_value(vars["project"].clone())?)),cx).await?;
            event(h,Event::WorkshopApply,cx).await?;
            h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::SelectPage("local-home".into()))))?;
            for _ in 0..4 {frame(h,cx).await?;}
            if h.update(cx,|app,_,cx|app.shell.read(cx).model.menu_open)? {
                h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::ToggleMenu)))?;
                frame(h,cx).await?;
            }
            shot(h,&out,"applied-home",cx)?;
            let root_geometry=h.update(cx,|_,w,cx|json!({"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"marks":cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter().filter(|(k,_)|k.starts_with("home-")||k.starts_with("fig-")||k.starts_with("appearance-local-home")).collect::<std::collections::BTreeMap<_,_>>()}))?;
            fs::write(out.join("applied-home-geometry.json"),serde_json::to_vec_pretty(&root_geometry)?)?;
            production.push(h.update(cx,|_,w,cx|json!({"name":"variables","computed":styles(cx,Some(w)),"viewport":root_geometry["viewport"],"marks":root_geometry["marks"]}))?);
            let applied=h.update(cx,|_,w,cx|cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().for_window(w,"hero-title").map(|s|s.patch.color))?;
            anyhow::ensure!(applied==Some(twilight_theme::native_style::Color::parse("#28564e")),"local home did not consume applied CSS");
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            for _ in 0..3{frame(h,cx).await?;}
            let reopened=h.update(cx,|app,_,_|app.shared.lock().unwrap().appearance_workspace.workshop.project.css.clone())?;
            anyhow::ensure!(reopened==vars["css"].as_str().unwrap(),"reopened editor lost CSS");
            event(h,Event::WorkshopUninstall,cx).await?;
            h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::SelectPage("local-home".into()))))?;
            for _ in 0..4{frame(h,cx).await?;}
            anyhow::ensure!(h.update(cx,|_,w,cx|ActiveThemeState::for_window(w,cx).is_some_and(|t|t.workshop_runtime.is_none()))?,"uninstall kept CSS");
            shot(h,&out,"uninstalled-home",cx)?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"production":production,"completed":false,"savedReadback":true,"appliedHome":true,"reopened":true,"uninstalled":true}))?)?;
            let actions=if controls{control_actions(h,&rt,&out,cx).await?}else{serde_json::Value::Null};
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"records":records,"production":production,"actions":actions,"completed":true,"savedReadback":true,"appliedHome":true,"reopened":true,"uninstalled":true}))?)?;
            cx.update_window(h.into(),|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=shot(h,&out,"failure-home-css",cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
