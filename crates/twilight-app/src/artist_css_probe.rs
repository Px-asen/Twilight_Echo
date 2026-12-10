//! The production ArtistDetail, native editors and shared SongList scrollport.
//! No foreground activation, system input, picker or physical audio endpoint.
use super::*;
use appearance_controller::Event;
use serde_json::Value;
use twilight_theme::WorkshopProject;
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;
use twilight_core::twilight_db::{library, local_catalog, metadata_work};

async fn frames(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..5 {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.clear();
            w.simulate_next_frame(cx); w.refresh(); w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor().timer(Duration::from_millis(60)).await;
    }
    Ok(())
}
async fn event(h: H, e: Event, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| push_event(&app.event_queue, AppEvent::AppearanceDomainEvent(e)))?;
    frames(h, cx).await
}
async fn ready(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..60 {
        frames(h, cx).await?;
        if h.update(cx, |app, _, cx| { let p = app.artist_profile.read(cx).observed();
            p["busy"] == false && !p["revision"].is_null() && p["error"] == "" })? { return Ok(()); }
    }
    anyhow::bail!("artist did not settle: {}", h.update(cx, |app, _, cx| app.artist_profile.read(cx).observed())?)
}
async fn press(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..8 {
        frames(h, cx).await?;
        let visible = h.update(cx, |app, w, cx| {
            let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|v| v.first())
                .ok_or_else(|| anyhow::anyhow!("missing artist target {id}"))?;
            let y = b[1] + b[3] / 2.;
            let center = w.viewport_size().height.as_f32() * 0.48;
            if y > 48. && y < w.viewport_size().height.as_f32() - 84. { return Ok(true); }
            let scroll = app.local_pages.read(cx).table_scroll.0.borrow().base_handle.clone();
            let offset = scroll.offset(); scroll.set_offset(gpui::point(offset.x, offset.y - px(y - center)));
            Ok::<_, anyhow::Error>(false)
        })??;
        if visible { click(h, id, cx)?; frames(h, cx).await?; return Ok(()); }
    }
    anyhow::bail!("artist target remains outside viewport: {id}")
}
async fn tab(h: H, index: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    press(h, &format!("artist-tab-{index}"), cx).await?;
    ready(h, cx).await
}
async fn type_note(h: H, note: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    press(h, "artist-text-input", cx).await?;
    super::super::lyrics_settings_probe::key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        for ch in note.chars() {
            let stroke = gpui::Keystroke { key: match ch { ' ' => "space".into(), '\n' => "enter".into(), _ => ch.to_string() },
                key_char: (ch != '\n').then(|| ch.to_string()), modifiers: Default::default() };
            w.dispatch_keystroke(stroke.clone(), cx);
            w.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }), cx);
        }
        Ok::<_, anyhow::Error>(())
    })??;
    frames(h, cx).await
}
fn seed(rt: &TwilightRuntime, fixture: &Value, input: &Path, out: &Path) -> anyhow::Result<()> {
    let db = rt.app().db();
    let old = db.read(|tx| { let mut q=tx.prepare("SELECT id FROM tracks")?;
        Ok(q.query_map([], |r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?) })?;
    rt.app().playback().clear_queue()?; library::remove_tracks(db, &old)?;
    let music=out.join("Music"); fs::create_dir(&music)?;
    for i in 0..3 { fs::copy(input.join(format!("cover-{i}.png")), out.join(format!("cover-{i}.png")))?; }
    fs::copy(input.join("artist-small.png"), out.join("artist-small.png"))?;
    let mut rows=Vec::new();
    for (i,t) in fixture["tracks"].as_array().unwrap().iter().enumerate() {
        let file=music.join(format!("track-{i}.wav")); let bytes=48000u32*2*2*60;
        let mut header=Vec::from(&b"RIFF"[..]); header.extend((bytes+36).to_le_bytes()); header.extend(b"WAVEfmt ");
        header.extend(16u32.to_le_bytes()); header.extend(1u16.to_le_bytes()); header.extend(2u16.to_le_bytes());
        header.extend(48000u32.to_le_bytes()); header.extend(192000u32.to_le_bytes()); header.extend(4u16.to_le_bytes());
        header.extend(16u16.to_le_bytes()); header.extend(b"data"); header.extend(bytes.to_le_bytes());
        fs::write(&file,header)?; fs::OpenOptions::new().write(true).open(&file)?.set_len(u64::from(bytes+44))?;
        rows.push(library::TrackInput { id:t["id"].as_str().unwrap().into(), title:t["title"].as_str().unwrap().into(),
            artist:t["artist"].as_str().unwrap().into(), album:t["album"].as_str().unwrap().into(),
            album_id:Some(t["albumId"].as_str().unwrap().into()), source:"local".into(), codec:"WAV".into(),
            file_path:file.to_string_lossy().into(), duration:60., added_at:1000+i as i64,
            release_date:Some("2024-09-12".into()), sample_rate:Some(48000), bits_per_sample:Some(16),
            cover_ref:(!t["cover"].is_null()).then(||out.join(format!("cover-{}.png",(i/2)%3)).to_string_lossy().into()),
            ..Default::default() });
    }
    library::upsert_tracks(db,&rows)?;
    while !local_catalog::backfill_batch(db,200)?.complete {}
    let seed=&fixture["seed"]; let a=seed["a"].as_str().unwrap(); let b=seed["b"].as_str().unwrap(); let tables=&seed["tables"];
    db.write(|tx| {
        for id in [a,b] { tx.execute("INSERT INTO catalog_entities VALUES(?,'artist','Echo Quartet','','source')",[id])?; }
        for (i,t) in rows.iter().enumerate() {
            let mut q=tx.prepare("SELECT id FROM catalog_sources WHERE provider='local' AND track_id=?")?;
            let sources=q.query_map([&t.id],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?; drop(q);
            for source in sources { tx.execute("DELETE FROM catalog_source_artists WHERE source_id=?",[&source])?;
                tx.execute("INSERT INTO catalog_source_artists VALUES(?,?)",(source,if i<26 {a}else{b}))?; }
        }
        for r in tables["metadata_entities"].as_array().unwrap() {
            tx.execute("INSERT INTO identity_targets VALUES(?,?,?,?,?)",(r["id"].as_str(),r["provider"].as_str(),r["kind"].as_str(),r["external_id"].as_str(),r["name"].as_str()))?;
        }
        for r in tables["metadata_subjects"].as_array().unwrap() {
            tx.execute("INSERT INTO metadata_subjects VALUES(?,?,?,?,?)",(r["id"].as_str(),r["revision"].as_i64(),r["target_id"].as_str(),r["mbid"].as_str(),r["state"].as_str()))?;
        }
        for r in tables["metadata_identity_links"].as_array().unwrap() {
            tx.execute("INSERT INTO metadata_identity_links VALUES(?,?,?,?,?,?)",(r["id"].as_str(),r["entity_id"].as_str(),r["kind"].as_str(),r["revision"].as_i64(),r["target_id"].as_str(),r["state"].as_str()))?;
        }
        for r in tables["metadata_identity_refs"].as_array().unwrap() {
            tx.execute("INSERT INTO metadata_identity_refs VALUES(?,?,?,?,?)",(r["provider"].as_str(),r["kind"].as_str(),r["id_type"].as_str(),r["value"].as_str(),r["target_id"].as_str()))?;
        }
        for r in tables["metadata_facts"].as_array().unwrap() {
            tx.execute("INSERT INTO metadata_facts VALUES(?,?,?,?,?)",(r["target_id"].as_str(),r["provider"].as_str(),r["field"].as_str(),r["language"].as_str(),r["payload"].as_str()))?;
        }
        for r in tables["metadata_overrides"].as_array().unwrap() {
            tx.execute("INSERT INTO metadata_overrides VALUES(?,?)",(r["entity_id"].as_str(),r["payload"].as_str()))?;
        }
        for r in tables["metadata_artwork_overrides"].as_array().unwrap() {
            tx.execute("INSERT INTO metadata_artwork_overrides VALUES(?,?)",(r["entity_id"].as_str(),r["payload"].as_str()))?;
        }
        tx.execute("UPDATE browse_revisions SET revision=revision+1 WHERE scope IN ('catalog','metadata')",[])?;
        Ok(())
    })?;
    rt.app().update_settings(|s| { s.library_folders=vec![music.to_string_lossy().into()];
        s.player_bar=Some(json!({"mode":"standard","modeSource":"user","visibility":"visible"})); })?;
    let queue=rows.iter().map(|t|twilight_core::twilight_db::queue::QueueInsertItem{track_id:t.id.clone(),snapshot_json:None}).collect::<Vec<_>>();
    rt.app().playback().load_tracks(&queue,0,twilight_core::PlaybackOrderMode::ListLoop,"library",false)?;
    Ok(())
}
fn snapshot(h:H,out:&Path,name:&str,source:&Value,cx:&mut AsyncApp)->anyhow::Result<Value>{
    h.update(cx,|app,w,cx|{
        hidden(w)?; w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        let audit=cx.global::<twilight_ui::audit::NativeUiAudit>(); let page=app.local_pages.read(cx);
        let scroll=page.table_scroll.0.borrow().base_handle.clone(); let prefix=format!("window:{:?}:",w.window_handle().window_id());
        let styles=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let styles=styles.iter().filter_map(|(key,s)|{let key=key.strip_prefix(&prefix)?;
            ["song-list","artist","identity","introduction","personal","editor","textarea","input.","select.","local-album","#local-artist-title"].iter().any(|p|key.starts_with(p))
                .then(||(key.to_owned(),json!({"properties":s.properties,"fontPx":s.font_px,"contentSize":s.content_size.map(|v|[v.width,v.height])}))) }).collect::<std::collections::BTreeMap<_,_>>();
        let marks=audit.elements.iter().filter(|(id,_)|["artist-","identity-","ai-identity-","sl-"].iter().any(|p|id.starts_with(p))).collect::<std::collections::BTreeMap<_,_>>();
        let result=json!({"name":name,"hidden":true,"source":source,"native":{"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"scroll":-scroll.offset().y.as_f32(),"limit":scroll.max_offset().y.as_f32(),"profile":app.artist_profile.read(cx).observed(),"identity":page.model.artist_identity,"marks":marks,"styles":styles,"controlStyles":audit.values.iter().filter(|(id,_)|id.contains("artist")||id.contains("textarea")).collect::<std::collections::BTreeMap<_,_>>()}});
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&result)?)?; Ok(result)
    })?
}
pub(super) fn start(h:H,rt:Arc<TwilightRuntime>,out:PathBuf,done:Arc<Mutex<Option<anyhow::Result<()>>>>,cx:&mut App){
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move|cx|{
        let result=async{
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_ARTIST_CSS_CASES")?);
            let fixture:Value=serde_json::from_slice(&fs::read(&input)?)?;
            seed(&rt,&fixture,input.parent().unwrap(),&out)?; super::library_css_probe::safe(&rt)?;
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            let mut records=Vec::new(); let mut installed=Vec::new(); let mut applied=String::new();
            let mut back_to_start = None;
            for case in fixture["records"].as_array().unwrap(){
                let name=case["name"].as_str().unwrap();let key=case["projectKey"].as_str().unwrap();
                if applied!=key {
                    let project=serde_json::from_value::<WorkshopProject>(fixture["projects"][key].clone())?;
                    h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?; frames(h,cx).await?;
                    event(h,Event::WorkshopImported(Ok(project)),cx).await?;
                    installed.push(super::home_shelves_css_probe::apply_workshop(h,&rt,cx).await?);
                    h.update(cx,|app,_,cx|app.set_active_tool(None,cx))?;applied=key.into();
                }
                let viewport=&case["computed"]["viewport"];
                super::resize_viewport(h,hwnd,[viewport[0].as_i64().unwrap()as i32,viewport[1].as_i64().unwrap()as i32],cx).await?;
                event(h,Event::SettingsCommand(AppearanceSettingsCommand::SetThemeMode(if name.ends_with("-dark"){"dark"}else{"pureWhite"}.into())),cx).await?;
                match name {
                    "artist-shared-overview"=>{h.update(cx,|app,_,cx|{app.navigate_to_page("artists",cx);app.refresh_library(cx);})?;
                        for _ in 0..50{frames(h,cx).await?;if h.update(cx,|app,_,cx|app.local_pages.read(cx).model.collection_grid.as_ref().is_some_and(|g|!g.loading&&g.artists.len()==1))?{break}}
                        press(h,"collection-card-0",cx).await?;ready(h,cx).await?;},
                    "artist-shared-manager"=>{press(h,"artist-manage",cx).await?;ready(h,cx).await?;},
                    "artist-personal-manager"=>{press(h,"artist-edit-current",cx).await?;ready(h,cx).await?;},
                    "artist-personal-overview"=>{press(h,"artist-manage",cx).await?;},
                    "artist-biography-expanded"=>{press(h,"artist-expand-intro",cx).await?;},
                    "artist-albums"=>tab(h,1,cx).await?,
                    "artist-albums-next"=>{press(h,"artist-shelf-next",cx).await?;for _ in 0..40{frames(h,cx).await?;if h.update(cx,|app,_,cx|app.artist_profile.read(cx).observed()["albums"]["offset"]==12)?{break}}},
                    "artist-songs"=>tab(h,2,cx).await?,"artist-participation-unavailable"=>tab(h,3,cx).await?,
                    "artist-identity"=>{tab(h,4,cx).await?;for _ in 0..50{frames(h,cx).await?;if h.update(cx,|app,_,cx|{let m=&app.local_pages.read(cx).model.artist_identity;!m.pending&&m.total==2})?{break}}},
                    "artist-other-identity"=>{press(h,&format!("identity-entry-{}",fixture["seed"]["b"].as_str().unwrap()),cx).await?;ready(h,cx).await?;},
                    "artist-other-overview"=>tab(h,0,cx).await?,
                    "artist-introduction-draft"=>{tab(h,4,cx).await?;press(h,&format!("identity-entry-{}",fixture["seed"]["a"].as_str().unwrap()),cx).await?;ready(h,cx).await?;
                        tab(h,0,cx).await?;press(h,"artist-manage",cx).await?;press(h,"artist-text",cx).await?;type_note(h,"  独立的介绍草稿\n第二行保留空白与换行。  ",cx).await?;},
                    "artist-two-drafts"=>press(h,"artist-clear-image",cx).await?,
                    "artist-personal-draft-review"=>{press(h,"artist-confirm",cx).await?;ready(h,cx).await?;anyhow::ensure!(h.update(cx,|app,_,cx|{let p=app.artist_profile.read(cx).observed();p["personalEditing"]=="HidePicture"&&p["personalNeedsReview"]==true&&p["introductionEditing"].is_null()})?,"one save discarded or authorized the other draft");},
                    "artist-introduction-saved"=>press(h,"artist-personal-cancel",cx).await?,
                    "artist-css-textarea"=>press(h,"artist-text",cx).await?,
                    "artist-authored-1180"=>{press(h,"artist-cancel",cx).await?;press(h,"artist-manage",cx).await?;},
                    _=>{},
                }
                ready(h,cx).await?;
                let top=case["computed"]["scrollTop"].as_f64().unwrap_or(0.)as f32;
                if name == "artist-back-to-start" {
                    let before = h.update(cx, |app, _, cx| app.artist_profile.read(cx).observed())?;
                    let previous: &Value = records.last().ok_or_else(|| anyhow::anyhow!("missing artist scroll reference"))?;
                    let selector = ".te-scroll-top:not(.te-scroll-companion)[data-te-scroll-top-visible=\"true\"]";
                    let bounds = &previous["native"]["marks"]["artist-scroll-top"][0];
                    let reference = &previous["source"]["nodes"][selector][0]["rect"];
                    anyhow::ensure!((0..4).all(|axis| {
                        bounds[axis].as_f64().zip(reference[axis].as_f64())
                            .is_some_and(|(a, b)| (a - b).abs() <= 2.)
                    }), "artist scroll control location: source {reference}, GPUI {bounds}");
                    click(h, "artist-scroll-top", cx)?;
                    frames(h, cx).await?;
                    frames(h, cx).await?;
                    let (after, scroll, button) = h.update(cx, |app, _, cx| {
                        (app.artist_profile.read(cx).observed(),
                            app.local_pages.read(cx).table_scroll.0.borrow().base_handle.offset().y,
                            cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("artist-scroll-top"))
                    })?;
                    anyhow::ensure!(scroll.as_f32().abs() < 1. && !button && before == after,
                        "back to start left scroll {scroll:?} or changed artist draft");
                    back_to_start = Some(json!({"source": reference,"native":bounds,"draftUnchanged":true}));
                } else {
                    h.update(cx,|app,_,cx|app.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(gpui::point(px(0.),px(-top))))?;
                    frames(h,cx).await?;
                }
                let record=snapshot(h,&out,name,&case["computed"],cx)?; records.push(record);
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":false,"records":records,"installed":installed}))?)?;
            }
            let q=json!({"collection":"Echo Quartet","name":"Echo Quartet","language":"zh-Hans","subject":fixture["seed"]["a"],"offset":0});
            let readback=metadata_work::execute(rt.app().db(),metadata_work::Command::ArtistProfile,json!([q,{},1796079600000i64]))?;
            anyhow::ensure!(readback["editor"]["override"]["value"]=="  独立的介绍草稿\n第二行保留空白与换行。  ","saved introduction changed whitespace or content");
            // Roving tab controls receive complete native down/up, not a direct state assignment.
            tab(h,0,cx).await?;super::super::lyrics_settings_probe::key(h,"right",cx)?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx,|app,_,cx|app.artist_profile.read(cx).observed()["tab"]==1)?,"right arrow did not move the active tab");
            super::super::lyrics_settings_probe::key(h,"end",cx)?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx,|app,_,cx|app.artist_profile.read(cx).observed()["tab"]==4)?,"End did not select Identity");
            super::super::lyrics_settings_probe::key(h,"home",cx)?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx,|app,_,cx|app.artist_profile.read(cx).observed()["tab"]==0)?,"Home did not return to Overview");
            h.update(cx,|app,_,cx|app.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(gpui::point(px(0.),px(0.))))?;
            frames(h,cx).await?;press(h,"artist-play-all",cx).await?;frames(h,cx).await?;
            let queue=rt.app().playback().snapshot();anyhow::ensure!(queue.window.as_ref().is_some_and(|w|w.queue.total==28),"play all lost artist members");
            rt.app().playback().pause()?;super::library_css_probe::safe(&rt)?;
            snapshot(h,&out,"artist-keyboard-and-playback",&Value::Null,cx)?;
            h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
            event(h,Event::WorkshopUninstall,cx).await?;frames(h,cx).await?;
            anyhow::ensure!(h.update(cx,|app,_,cx|app.appearance_domain.applied_workshop.is_none()&&ActiveThemeState::global(cx).workshop_runtime.is_none())?,"artist uninstall retained runtime");
            h.update(cx,|app,_,cx|app.set_active_tool(None,cx))?;frames(h,cx).await?;
            snapshot(h,&out,"artist-uninstalled",&Value::Null,cx)?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"hidden":true,"audio":"bridge-pcm","originalCases":input,"records":records,"installed":installed,"readback":readback,"backToStart":back_to_start,"keyboard":["Right","End","Home"],"queueCount":28,"uninstalled":true}))?)?;
            h.update(cx,|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;Ok::<_,anyhow::Error>(())
        }.await;
        if let Err(e)=&result{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));let _=snapshot(h,&out,"failure",&Value::Null,cx);}
        *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
