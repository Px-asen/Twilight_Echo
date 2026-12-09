//! Saved original collection projects in the real hidden native library routes.
use super::*;
use appearance_controller::Event;
use serde_json::Value;
use twilight_theme::WorkshopProject;
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

async fn frames(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..5 {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .clear();
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(Duration::from_millis(60))
            .await;
    }
    Ok(())
}
async fn event(h: H, value: Event, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| {
        push_event(&app.event_queue, AppEvent::AppearanceDomainEvent(value))
    })?;
    frames(h, cx).await
}
fn pointer(h: H, id: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let p = if let Some(id) = id {
            let a = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
            let b = a
                .get(id)
                .and_then(|v| v.first())
                .ok_or_else(|| anyhow::anyhow!("missing collection target {id}"))?;
            gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.))
        } else {
            gpui::point(px(14.), px(18.))
        };
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn focus_first(h: H, kind: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    pointer(h, None, cx)?;
    cx.update_window(h.into(), |_, w, cx| w.blur(cx))?;
    for _ in 0..80 {
        super::super::lyrics_settings_probe::key(h, "tab", cx)?;
        frames(h, cx).await?;
        let focused = h.update(cx, |app, w, cx| {
            let first = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get("collection-card-0")
                .and_then(|v| v.first());
            let focused = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .iter()
                .any(|(k, b)| k.starts_with("collection-focused:") && b.first() == first);
            let _ = app;
            let _ = w;
            focused
        })?;
        if focused {
            return Ok(());
        }
    }
    anyhow::bail!("Tab did not focus first {kind} card")
}
fn snapshot(
    h: H,
    out: &Path,
    name: &str,
    source: &Value,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    h.update(cx,|app,w,cx|{
        hidden(w)?;w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        let page=app.local_pages.read(cx);let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let styles=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();let prefix=format!("window:{:?}:",w.window_handle().window_id());
        let styles=styles.iter().filter_map(|(k,s)|{let k=k.strip_prefix(&prefix)?;if !["song-list","grid-view","song-list-header","title-","view-stats","header-right","collection-","card-grid","artist-","album-","local-album-","playlist-","az-index","active","search-","input.","select.","empty-"].iter().any(|p|k.starts_with(p)){return None}Some((k.to_owned(),json!({"properties":s.properties,"fontPx":s.font_px,"contentSize":s.content_size.map(|v|[v.width,v.height])}))) }).collect::<std::collections::BTreeMap<_,_>>();
        let marks=a.elements.iter().filter(|(k,_)|k.starts_with("collection-")||k.starts_with("sl-")).collect::<std::collections::BTreeMap<_,_>>();
        let card_count=marks.keys().filter(|k|k.strip_prefix("collection-card-").is_some_and(|v|v.parse::<usize>().is_ok())).count();anyhow::ensure!(card_count<100,"unbounded collection render: {card_count}");
        let geometry=a.values.get("collection-css-geometry").and_then(|v|serde_json::from_str::<Value>(v).ok());
        let scroll=page.grid_scroll.0.borrow().base_handle.clone();
        let result=json!({"name":name,"hidden":true,"source":source,"native":{"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"scroll":-scroll.offset().y.as_f32(),"limit":scroll.max_offset().y.as_f32(),"geometry":geometry,"marks":marks,"styles":styles,"controlStyles":a.values.iter().filter(|(k,_)|k.starts_with("collection-style:")).collect::<std::collections::BTreeMap<_,_>>(),"grid":page.model.collection_grid,"folderCount":page.model.curation.folders.len(),"folder":page.model.curation.active_folder,"album":page.model.selected_album,"artist":page.model.selected_artist,"search":page.model.search_query}});
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&result)?)?;Ok(result)
    })?
}
fn seed(rt: &TwilightRuntime, fixture: &Value, source: &Path, out: &Path) -> anyhow::Result<()> {
    use twilight_core::twilight_db::library::{TrackInput, remove_tracks, upsert_tracks};
    // This runner owns a fresh profile created by appearance_studio_probe.
    let ids = rt.app().db().read(|db| {
        let mut q = db.prepare("SELECT id FROM tracks")?;
        let ids = q
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    })?;
    rt.app().playback().clear_queue()?;
    remove_tracks(rt.app().db(), &ids)?;
    let music = out.join("Music");
    fs::create_dir(&music)?;
    for i in 0..3 {
        fs::copy(
            source.join(format!("cover-{i}.png")),
            out.join(format!("cover-{i}.png")),
        )?;
    }
    let tracks = fixture["tracks"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("source tracks absent"))?;
    let mut inputs = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        let letter = (b'A' + (i / 16) as u8) as char;
        let folder = music.join(format!("{letter} collection"));
        fs::create_dir_all(&folder)?;
        let file = folder.join(format!("collection-{i}.wav"));
        if i < 2 {
            let mut header = Vec::from(&b"RIFF"[..]);
            let bytes = 48000u32 * 2 * 2 * 180;
            header.extend((bytes + 36).to_le_bytes());
            header.extend(b"WAVEfmt ");
            header.extend(16u32.to_le_bytes());
            header.extend(1u16.to_le_bytes());
            header.extend(2u16.to_le_bytes());
            header.extend(48000u32.to_le_bytes());
            header.extend(192000u32.to_le_bytes());
            header.extend(4u16.to_le_bytes());
            header.extend(16u16.to_le_bytes());
            header.extend(b"data");
            header.extend(bytes.to_le_bytes());
            fs::write(&file, header)?;
            std::fs::OpenOptions::new()
                .write(true)
                .open(&file)?
                .set_len(u64::from(bytes + 44))?;
        }
        inputs.push(TrackInput {
            id: t["id"].as_str().unwrap().into(),
            title: t["title"].as_str().unwrap().into(),
            album: t["album"].as_str().unwrap().into(),
            album_id: Some(t["albumId"].as_str().unwrap().into()),
            artist: t["artist"].as_str().unwrap().into(),
            genre: t["genre"].as_str().unwrap().into(),
            source: "local".into(),
            file_path: file.to_string_lossy().into(),
            duration: 180.,
            added_at: 1000 + i as i64,
            release_date: Some("2024-09-12".into()),
            cover_ref: (!t["cover"].is_null()).then(|| {
                out.join(format!("cover-{}.png", i % 3))
                    .to_string_lossy()
                    .into()
            }),
            sample_rate: Some(48000),
            bits_per_sample: Some(16),
            codec: "WAV".into(),
            ..Default::default()
        });
    }
    upsert_tracks(rt.app().db(), &inputs)?;
    rt.app().update_settings(|s| {
        s.library_folders = vec![music.to_string_lossy().into()];
        s.player_bar = Some(json!({"mode":"standard","modeSource":"user","visibility":"visible"}));
    })?;
    let items = inputs
        .iter()
        .map(|t| twilight_core::twilight_db::queue::QueueInsertItem {
            track_id: t.id.clone(),
            snapshot_json: None,
        })
        .collect::<Vec<_>>();
    rt.app().playback().load_tracks(
        &items,
        0,
        twilight_core::PlaybackOrderMode::ListLoop,
        "library",
        false,
    )?;
    Ok(())
}
async fn route(h: H, kind: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.handle_local_action(LocalPagesAction::SetSearchQuery(String::new()), cx);
        app.navigate_to_page(kind, cx);
        app.refresh_library(cx);
    })?;
    for _ in 0..50 {
        frames(h, cx).await?;
        let ready = h.update(cx, |app, _, cx| {
            let p = app.local_pages.read(cx);
            if kind == "folders" {
                p.model.curation.folders.len() == 27
            } else {
                p.model.collection_grid.as_ref().is_some_and(|m| {
                    !m.loading
                        && m.error.is_none()
                        && if kind == "albums" {
                            m.albums.len() == 416
                        } else {
                            m.artists.len() == 416
                        }
                })
            }
        })?;
        if ready {
            return Ok(());
        }
    }
    anyhow::bail!("{kind} route did not load complete fixture")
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
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_COLLECTION_CSS_CASES")?);let fixture:Value=serde_json::from_slice(&fs::read(&input)?)?;
            seed(&rt,&fixture,input.parent().unwrap(),&out)?;super::library_css_probe::safe(&rt)?;
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            let mut records=Vec::new();let mut applied=String::new();let mut kind=String::new();let mut installed=Vec::new();
            for case in fixture["records"].as_array().unwrap(){
                let name=case["name"].as_str().unwrap();let target=case["kind"].as_str().unwrap();let key=case["projectKey"].as_str().unwrap();
                pointer(h,None,cx)?;cx.update_window(h.into(),|_,w,cx|w.blur(cx))?;
                if applied!=key {
                    let project=serde_json::from_value::<WorkshopProject>(fixture["projects"][key].clone())?;
                    h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
                    event(h,Event::WorkshopImported(Ok(project)),cx).await?;
                    installed.push(super::home_shelves_css_probe::apply_workshop(h,&rt,cx).await?);applied=key.into();
                    h.update(cx,|app,_,cx|app.navigate_to_page(target,cx))?;
                }
                if kind!=target {route(h,target,cx).await?;kind=target.into();}
                let width=case["computed"]["viewport"][0].as_i64().unwrap()as i32;
                cx.background_executor().spawn(async move{super::super::settings_navigation_probe::size_hidden(hwnd,width,800)}).await?;
                event(h,Event::SettingsCommand(AppearanceSettingsCommand::SetThemeMode(if name.ends_with("-dark"){"dark"}else{"pureWhite"}.into())),cx).await?;
                if name.ends_with("-empty") {h.update(cx,|app,_,cx|app.handle_local_action(LocalPagesAction::SetSearchQuery("no-matching-collection".into()),cx))?;}else{h.update(cx,|app,w,cx|{if !app.local_pages.read(cx).model.search_query.is_empty(){app.handle_local_action(LocalPagesAction::SetSearchQuery(String::new()),cx)}if !name.ends_with("letter-m"){app.local_pages.read(cx).grid_scroll.0.borrow().base_handle.set_offset(gpui::point(px(0.),px(0.)));}w.refresh()})?;}
                frames(h,cx).await?;
                if name.ends_with("-hover"){pointer(h,Some("collection-card-0"),cx)?;}
                if name.ends_with("-focus"){focus_first(h,target,cx).await?;}
                if name.ends_with("letter-m"){click(h,"sl-az-M",cx)?;pointer(h,None,cx)?;}
                frames(h,cx).await?;
                let record=snapshot(h,&out,name,&case["computed"],cx)?;
                if name.ends_with("letter-m"){anyhow::ensure!(record["native"]["scroll"].as_f64().is_some_and(|v|v>500.),"alphabet did not move");}
                records.push(record);fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":false,"records":records,"installed":installed}))?)?;
                if name.ends_with("-focus") {
                    super::super::lyrics_settings_probe::key(h,if target=="artists"{"space"}else{"enter"},cx)?;frames(h,cx).await?;
                    let detail=snapshot(h,&out,&format!("{target}-keyboard-open"),&Value::Null,cx)?;
                    match target{"albums"=>anyhow::ensure!(detail["native"]["album"]["id"]=="id:album-0"),"artists"=>anyhow::ensure!(detail["native"]["artist"]["name"]=="A Ensemble 000"),_=>anyhow::ensure!(detail["native"]["folder"].as_str().is_some_and(|p|p.to_lowercase().ends_with("a collection")))}
                    route(h,target,cx).await?;
                }
            }
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
            event(h,Event::WorkshopUninstall,cx).await?;
            for _ in 0..50{frames(h,cx).await?;if h.update(cx,|app,_,cx|app.appearance_domain.applied_workshop.is_none()&&ActiveThemeState::global(cx).workshop_runtime.is_none())?{break;}}
            anyhow::ensure!(h.update(cx,|app,_,cx|app.appearance_domain.applied_workshop.is_none()&&ActiveThemeState::global(cx).workshop_runtime.is_none())?,"collection uninstall retained runtime");
            route(h,"albums",cx).await?;frames(h,cx).await?;snapshot(h,&out,"albums-uninstalled",&Value::Null,cx)?;
            super::library_css_probe::safe(&rt)?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"originalCases":input,"records":records,"installed":installed,"keyboard":["album Enter","artist Space","folder Enter"],"uninstalled":true,"hidden":true,"audio":"bridge-pcm"}))?)?;
            h.update(cx,|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=snapshot(h,&out,"failure",&Value::Null,cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
