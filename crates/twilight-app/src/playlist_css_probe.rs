//! Saved source playlist projects on the production shelf and manual SongList.
use super::*;
use appearance_controller::Event;
use serde_json::Value;
use twilight_core::twilight_db::{library, personal};
use twilight_theme::WorkshopProject;
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

async fn frames(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update(|cx| cx.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.clear());
    frame(h, cx).await
}
async fn event(h: H, value: AppEvent, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| push_event(&app.event_queue, value))?;
    frames(h, cx).await
}
fn pointer(h: H, id: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let position = if let Some(id) = id {
            let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id)
                .and_then(|b| b.first()).ok_or_else(|| anyhow::anyhow!("playlist target absent: {id}"))?;
            gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.))
        } else { gpui::point(px(10.), px(42.)) };
        w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position, ..Default::default() }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn focus(h: H, id: &str, input: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    pointer(h, None, cx)?;
    cx.update_window(h.into(), |_, w, cx| w.blur(cx))?;
    for _ in 0..90 {
        super::super::lyrics_settings_probe::key(h, "tab", cx)?;
        frames(h, cx).await?;
        let focused = h.update(cx, |_, w, cx| {
            let key = if input { format!("native-input-focus:{id}") }
                else { format!("window:{:?}:playlist-state-{id}", w.window_handle().window_id()) };
            cx.global::<twilight_ui::audit::NativeUiAudit>().values.get(&key)
                .and_then(|v| serde_json::from_str::<Value>(v).ok())
                .is_some_and(|v| v["focusVisible"] == true)
        })?;
        if focused { return Ok(()); }
    }
    anyhow::bail!("keyboard Tab did not reach {id}")
}
fn persistence(rt: &TwilightRuntime) -> anyhow::Result<Value> {
    let rows = personal::list_playlists(rt.app().db())?.into_iter().map(|p| {
        let members = personal::get_playlist_items(rt.app().db(), &p.id)?;
        Ok(json!({"playlist":p,"members":members}))
    }).collect::<anyhow::Result<Vec<_>>>()?;
    Ok(json!(rows))
}
fn seed(rt: &Arc<TwilightRuntime>, fixture: &Value, out: &Path) -> anyhow::Result<()> {
    let ids = rt.app().db().read(|db| {
        let mut stmt = db.prepare("SELECT id FROM tracks")?;
        Ok(stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?)
    })?;
    rt.app().playback().clear_queue()?;
    library::remove_tracks(rt.app().db(), &ids)?;
    let music = out.join("Music"); fs::create_dir(&music)?;
    let mut inputs = Vec::new();
    for t in fixture["tracks"].as_array().ok_or_else(|| anyhow::anyhow!("original tracks absent"))? {
        let id = t[0].as_str().unwrap();
        let file = music.join(format!("{id}.wav"));
        let rate = t[4].as_u64().unwrap();
        let bits = t[5].as_u64().unwrap();
        let duration = t[6].as_f64().unwrap();
        write_silent_wave(&file, rate.try_into()?, bits.try_into()?, duration)?;
        inputs.push(library::TrackInput {
            id: id.into(), title: t[1].as_str().unwrap().into(),
            artist: t[2].as_str().unwrap().into(), album: t[3].as_str().unwrap().into(),
            source: "local".into(), file_path: file.to_string_lossy().into(),
            sample_rate: Some(rate.try_into()?), bits_per_sample: Some(bits.try_into()?),
            duration, codec: "WAV".into(), added_at: 1764057600000,
            ..Default::default()
        });
    }
    library::upsert_tracks(rt.app().db(), &inputs)?;
    super::super::manual_members_probe::seed_shelf(rt)?;
    let cover = out.join("shelf-cover.svg");
    fs::write(&cover, r##"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="64"><path fill="#294f48" d="M0 0h96v64H0z"/><path fill="#e1bd83" d="M0 0h32v64H0z"/><circle fill="#b7759a" cx="65" cy="32" r="19"/></svg>"##)?;
    rt.app().db().write(|db| {
        db.execute("UPDATE playlists SET cover_ref=?1 WHERE id='shelf-manual'", [cover.to_string_lossy().as_ref()])?;
        Ok(())
    })?;
    rt.app().update_settings(|s| {
        s.track_activation_mode = twilight_core::TrackActivationMode::DoubleClick;
        s.player_bar = Some(json!({"mode":"compact","modeSource":"user","visibility":"visible"}));
    })?;
    let items = inputs.iter().map(|t| twilight_core::twilight_db::queue::QueueInsertItem {
        track_id: t.id.clone(),
        snapshot_json: None,
    }).collect::<Vec<_>>();
    let start = items.iter().position(|item| item.track_id == "a1")
        .ok_or_else(|| anyhow::anyhow!("source transport track a1 is absent"))?;
    let playback = rt.app().playback();
    playback.set_volume(0.)?;
    let state = playback.load_tracks(&items, start, twilight_core::PlaybackOrderMode::ListLoop, "library", false)?;
    anyhow::ensure!(state.clock.track_id == "a1" && state.clock.state == twilight_core::PlaybackTransportState::Paused,
        "fixture transport did not load Daybreak paused: {:?}", state.clock);
    Ok(())
}
async fn route(h: H, playlist: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.navigate_to_page("playlists", cx);
        app.handle_local_action(LocalPagesAction::SetPlaylistSearch(String::new()), cx);
        app.handle_local_action(LocalPagesAction::SetSearchQuery(String::new()), cx);
        if let Some(id) = playlist { app.handle_local_action(LocalPagesAction::OpenPlaylist(id.into()), cx); }
        app.refresh_library(cx);
    })?;
    for _ in 0..45 {
        frames(h, cx).await?;
        if h.update(cx, |app, _, cx| {
            let p = app.local_pages.read(cx);
            if let Some(id) = playlist { p.model.selected_playlist.as_ref().is_some_and(|p| p.id == id) && p.library_rows.is_some() }
            else { cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("playlist-grid") }
        })? { return Ok(()); }
    }
    anyhow::bail!("playlist route did not settle: {playlist:?}")
}
async fn apply(h: H, rt: &Arc<TwilightRuntime>, project: &Value, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let project: WorkshopProject = serde_json::from_value(project.clone())?;
    h.update(cx, |app, _, cx| app.set_active_tool(Some(TitleBarTool::Appearance), cx))?;
    frames(h, cx).await?;
    event(h, AppEvent::AppearanceDomainEvent(Event::WorkshopImported(Ok(project))), cx).await?;
    super::home_shelves_css_probe::apply_workshop(h, rt, cx).await
}
fn snapshot(h: H, out: &Path, name: &str, source: &Value, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx, |app, w, cx| {
        hidden(w)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        let p = app.local_pages.read(cx);
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let styles = cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let prefix = format!("window:{:?}:", w.window_handle().window_id());
        let styles = styles.iter().filter_map(|(key, style)| {
            let key = key.strip_prefix(&prefix)?;
            Some((key, json!({"properties":style.properties,"fontPx":style.font_px,"contentSize":style.content_size.map(|s|[s.width,s.height])})))
        }).collect::<std::collections::BTreeMap<_, _>>();
        let marks = audit.elements.iter().filter(|(key,_)| *key == "application-playlists-page" || ["pl-","playlist-","manual-","shelf-","sl-","library-row-","dlg-"].iter().any(|prefix|key.starts_with(prefix)))
            .collect::<std::collections::BTreeMap<_, _>>();
        let rows = marks.keys().filter(|key|key.starts_with("library-row-")).count();
        anyhow::ensure!(rows < 80, "manual rendering is no longer bounded: {rows} rows");
        let geometry = audit.values.get(&format!("library-scroll:{:?}",w.window_handle().window_id()))
            .and_then(|value|serde_json::from_str::<Value>(value).ok());
        let shell = app.shell.read(cx);
        let shell_geometry = shell.resolve_geometry_with_theme(ActiveThemeState::for_window(w,cx));
        let mut usable_bottom = w.viewport_size().height.as_f32();
        if shell.model.window.has_player_bar && !shell_geometry.player_bar.presentation.hidden
            && (!shell_geometry.player_bar.presentation.auto_hide || shell.model.auto_hide_revealed) {
            if let Some(player) = shell_geometry.custom_grid.as_ref().map_or(Some(shell_geometry.player_bar.bounds), |g| g.player_bar) {
                usable_bottom = usable_bottom.min(player.y);
            }
        }
        let value = json!({"name":name,"source":source,"hidden":true,"native":{
            "windowId":format!("{:?}",w.window_handle().window_id()),
            "viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],
            "tone":ActiveThemeState::for_window(w,cx).map(|t|t.tone),"marks":marks,"styles":styles,
            "cssValues":audit.values,"playlists":p.model.playlists,"selectedPlaylist":p.model.selected_playlist,
            "total":p.library_rows.as_ref().map(|r|r.total),"geometry":geometry,
            "usableViewport":[0.,shell_geometry.frame.titlebar_height,w.viewport_size().width.as_f32(),usable_bottom-shell_geometry.frame.titlebar_height],
            "selection":p.selection.selected_ranges,"selected":p.selection.selected_count(),"query":p.model.playlist_search_query,
            "repairPending":p.model.maintenance.playlist_repair_picker_pending,"repairBusy":p.model.maintenance.playlist_repair_busy,
            "exportFormat":p.model.maintenance.effective_playlist_export_format(),"dialog":format!("{:?}",app.dialogs_host.read(cx).model.active_dialog),
            "dialogError":app.dialogs_host.read(cx).model.playlist_dialog_error,
            "scroll":-p.table_scroll.0.borrow().base_handle.offset().y.as_f32(),"limit":p.table_scroll.0.borrow().base_handle.max_offset().y.as_f32()
        }});
        fs::write(out.join(format!("{name}.json")), serde_json::to_vec_pretty(&value)?)?;
        Ok(value)
    })?
}
async fn wheel(h: H, delta: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent {
            position:gpui::point(w.viewport_size().width/2.,w.viewport_size().height/2.),
            delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(delta))),..Default::default()
        }),cx);
        Ok::<_,anyhow::Error>(())
    })??;
    frames(h,cx).await
}
pub(super) fn start(h:H,rt:Arc<TwilightRuntime>,out:PathBuf,done:Arc<Mutex<Option<anyhow::Result<()>>>>,cx:&mut App) {
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move |cx| {
        let result=async {
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_PLAYLIST_CSS_CASES")?);
            let fixture:Value=serde_json::from_slice(&fs::read(&input)?)?;
            seed(&rt,&fixture,&out)?;
            let before=persistence(&rt)?;
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            let mut records=Vec::new();let mut installed=Vec::new();
            for case in fixture["cases"].as_array().unwrap() {
                let name=case["name"].as_str().unwrap();
                installed.push(apply(h,&rt,&case["project"],cx).await?);
                let width=case["width"].as_i64().unwrap()as i32;
                super::resize_viewport(h,hwnd,[width,900],cx).await?;
                event(h,AppEvent::AppearanceDomainEvent(Event::SettingsCommand(AppearanceSettingsCommand::SetThemeMode(case["tone"].as_str().unwrap_or("pureWhite").into()))),cx).await?;
                route(h,(case["page"]=="manual").then_some("shelf-manual"),cx).await?;
                pointer(h,None,cx)?;
                if let Some(query)=case["query"].as_str() {
                    click(h,"playlist-library-search",cx)?;
                    super::super::lyrics_settings_probe::key(h,"ctrl-a",cx)?;
                    // The input listener updates the window root. Dispatch on
                    // the untyped window so the root isn't already borrowed.
                    cx.update_window(h.into(),|_,w,cx|{
                        hidden(w)?;
                        let mut key=gpui::Keystroke::parse("a")?;
                        key.key_char=Some(query.into());
                        w.dispatch_keystroke(key.clone(),cx);
                        w.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent{keystroke:key}),cx);
                        Ok::<_,anyhow::Error>(())
                    })??;
                    frames(h,cx).await?;
                }
                if case["createError"]==true {
                    click(h,"pl-new-btn",cx)?;frames(h,cx).await?;
                    click(h,"dlg-confirm",cx)?;frames(h,cx).await?;
                    anyhow::ensure!(h.update(cx,|app,_,cx|app.dialogs_host.read(cx).model.playlist_dialog_error=="请输入歌单名称")?,"empty shelf name did not report source error");
                }
                if let Some(format)=case["exportFormat"].as_str() {
                    click(h,"manual-export-format",cx)?;frames(h,cx).await?;
                    click(h,&format!("manual-export-{format}"),cx)?;frames(h,cx).await?;
                }
                if case["repairPending"]==true {
                    // The actual OS picker is a separate acceptance surface. Stage its
                    // in-flight presenter state without stealing the user's foreground.
                    h.update(cx,|app,_,cx|app.local_pages.update(cx,|p,cx|{p.model.maintenance.playlist_repair_picker_pending=true;cx.notify();}))?;
                    frames(h,cx).await?;
                    click(h,"playlist-repair-folder",cx)?;frames(h,cx).await?;
                    anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).model.maintenance.playlist_repair_picker_pending)?,"disabled repair button changed pending state");
                }
                let first=h.update(cx,|app,_,cx|app.local_pages.read(cx).model.playlists.first().map(|p|p.id.clone()))?;
                if case["hoverTarget"].is_string() { pointer(h,Some(&format!("pl-surface-{}",first.as_ref().unwrap())),cx)?; }
                if let Some(target)=case["focusTarget"].as_str() {
                    let (id,input)=match target {
                        ".card-open"=>(format!("pl-card-{}",first.unwrap()),false),
                        "[aria-label=搜索歌单]"=>("playlist-library-search".into(),true),
                        "[aria-label=导出歌单格式]"=>("manual-export-format".into(),false),
                        _=>anyhow::bail!("unknown source focus target {target}")
                    };
                    focus(h,&id,input,cx).await?;
                }
                frames(h,cx).await?;
                let record=snapshot(h,&out,name,&case["source"],cx)?;
                let actual = &record["native"]["viewport"];
                let expected = &case["source"]["viewport"];
                anyhow::ensure!(actual[0].as_f64() == expected[0].as_f64() && actual[1].as_f64() == expected[1].as_f64(),
                    "{name}: native playlist viewport {actual} differs from source {expected}");
                records.push(record);
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":false,"records":records,"installed":installed}))?)?;
                if case["createError"]==true {click(h,"dlg-cancel",cx)?;frames(h,cx).await?;}
                if case["repairPending"]==true {
                    event(h,AppEvent::LocalDomainEvent(local_actions_controller::Event::Maintenance(local_actions_controller::MaintenanceEvent::RepairFolderPickerFinished(Ok(())))) ,cx).await?;
                    anyhow::ensure!(!h.update(cx,|app,_,cx|app.local_pages.read(cx).model.maintenance.playlist_repair_picker_pending)?);
                }
            }
            anyhow::ensure!(persistence(&rt)?==before,"playlist styles changed stored descriptors or occurrence identities");
            // The 408-entry oracle exercises the new CSS-aware page virtualization.
            super::super::manual_members_probe::seed(&rt)?;
            let author=fixture["cases"].as_array().unwrap().iter().find(|c|c["name"]=="manual-row-height").unwrap();
            installed.push(apply(h,&rt,&author["project"],cx).await?);
            super::resize_viewport(h,hwnd,[1180,900],cx).await?;
            event(h,AppEvent::AppearanceDomainEvent(Event::SettingsCommand(AppearanceSettingsCommand::SetThemeMode("pureWhite".into()))),cx).await?;
            route(h,Some("source"),cx).await?;
            wheel(h,40000.,cx).await?;
            let top=snapshot(h,&out,"manual-height-top",&fixture["long"][0]["state"],cx)?;
            anyhow::ensure!(top["native"]["total"]==408&&top["native"]["geometry"]["stride"]==88.,"manual important row height was not used by virtualization");
            exposed_row(&top,0)?;
            wheel(h,-40000.,cx).await?;
            let bottom=snapshot(h,&out,"manual-height-bottom",&fixture["long"][1]["state"],cx)?;
            anyhow::ensure!(bottom["native"]["marks"]["library-row-407"].is_array(),"last manual occurrence disappeared");
            exposed_row(&bottom,407)?;
            super::library_css_probe::mouse(h,Some(407),true,true,cx)?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx,|app,_,cx|{let p=app.local_pages.read(cx);p.selection.selected_count()==1&&p.selection.selected_ranges==vec![(407,408)]})?,"last-row pointer selected a different occurrence");
            snapshot(h,&out,"manual-height-last-selected",&Value::Null,cx)?;
            route(h,None,cx).await?;
            // One full Enter activation opens once; a modifier chord must not open.
            let selected_before = h.update(cx, |app, _, cx|
                app.local_pages.read(cx).model.selected_playlist.as_ref().map(|p| p.id.clone()))?;
            focus(h,"pl-card-shelf-manual",false,cx).await?;
            super::super::lyrics_settings_probe::key(h,"ctrl-enter",cx)?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx, |app, _, cx| {
                let selected = app.local_pages.read(cx).model.selected_playlist.as_ref().map(|p| &p.id);
                selected == selected_before.as_ref()
                    && cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("playlist-grid")
            })?, "modified Enter activated shelf card");
            super::super::lyrics_settings_probe::key(h,"enter",cx)?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).model.selected_playlist.as_ref().is_some_and(|p|p.id=="shelf-manual"))?,"shelf Enter did not open selected playlist");
            snapshot(h,&out,"shelf-keyboard-open",&Value::Null,cx)?;
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
            event(h,AppEvent::AppearanceDomainEvent(Event::WorkshopUninstall),cx).await?;
            for _ in 0..40 {frames(h,cx).await?;if h.update(cx,|app,_,cx|app.appearance_domain.applied_workshop.is_none()&&ActiveThemeState::global(cx).workshop_runtime.is_none())?{break;}}
            anyhow::ensure!(h.update(cx,|app,_,cx|app.appearance_domain.applied_workshop.is_none()&&ActiveThemeState::global(cx).workshop_runtime.is_none())?,"playlist uninstall retained runtime");
            route(h,Some("source"),cx).await?;wheel(h,40000.,cx).await?;
            let restored=snapshot(h,&out,"manual-height-restored",&Value::Null,cx)?;
            anyhow::ensure!(restored["native"]["geometry"]["stride"]==68.,"uninstall retained authored row height");
            super::library_css_probe::safe(&rt)?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"records":records,"installed":installed,"originalCases":input,"originalLong":fixture["originalLong"],"longEntries":408,"cssPersistenceReadback":true,"rowHeightRestore":true,"keyboardOpen":true,"pendingRepairMethod":"staged picker presenter; normal cancellation event; OS dialog not opened","hidden":true,"audio":"bridge-pcm"}))?)?;
            h.update(cx,|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;
            Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(error)=&result {let _=fs::write(out.join("failure.txt"),format!("{error:#}"));let _=snapshot(h,&out,"failure",&Value::Null,cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
fn exposed_row(record:&Value,index:usize)->anyhow::Result<()> {
    let rect=&record["native"]["marks"][format!("library-row-{index}")][0];
    let area=&record["native"]["usableViewport"];
    let y=rect[1].as_f64().ok_or_else(||anyhow::anyhow!("row {index} has no painted bounds"))?;
    let height=rect[3].as_f64().unwrap();
    let top=area[1].as_f64().unwrap();let bottom=top+area[3].as_f64().unwrap();
    anyhow::ensure!(y>=top-0.5&&y+height<=bottom+0.5,"row {index} is obscured by native chrome: y={y}, h={height}, usable={top}..{bottom}");
    Ok(())
}
