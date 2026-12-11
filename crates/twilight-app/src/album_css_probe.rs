//! AlbumDetailHeader and the real album query through installed Workshop CSS.
use super::*;
use super::library_css_probe::{event,frames,resize,safe};
use appearance_controller::Event;
use twilight_theme::WorkshopProject;
use twilight_core::twilight_db::{library,personal};
use twilight_ui::workspaces::{appearance_workspace::AppearanceWorkspaceTab,settings_workspace::AppearanceSettingsCommand};

fn queue(rt:&TwilightRuntime)->anyhow::Result<serde_json::Value>{
    let q=rt.app().playback().snapshot().window.ok_or_else(||anyhow::anyhow!("album queue absent"))?;
    let ids=twilight_core::twilight_db::queue::read_queue_page(rt.app().db(),&q.queue.id,0,12)?.items.into_iter().map(|r|r.track_id).collect::<Vec<_>>();
    Ok(json!({"current":q.current.map(|r|r.track_id),"index":q.queue.index,"total":q.queue.total,"ids":ids}))
}
fn mouse(h:H,index:Option<usize>,click:bool,control:bool,cx:&mut AsyncApp)->anyhow::Result<()> {
    if index.is_some(){return super::library_css_probe::mouse(h,index,click,control,cx)}
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position:gpui::point(px(12.),px(50.)),..Default::default()}),cx);Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
fn snap(h:H,rt:&TwilightRuntime,out:&Path,name:&str,source:&serde_json::Value,cx:&mut AsyncApp)->anyhow::Result<serde_json::Value>{
    shot(h,out,name,cx)?;
    let native=h.update(cx,|app,w,cx|{
        let page=app.local_pages.read(cx);let audit=cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let prefix=format!("window:{:?}:",w.window_handle().window_id());
        let styles=audit.iter().filter_map(|(key,value)|{let key=key.strip_prefix(&prefix)?;
            if !["#local-album-title","album-","entity-metadata","metadata-","roon-","overview-","song-list","table-view","track-","col-","duration-","genre-","search-","library-filter","selection-"].iter().any(|p|key.starts_with(p)){return None;}
            Some((key.to_owned(),json!({"properties":value.properties,"contentSize":value.content_size.map(|s|[s.width,s.height]),"fontPx":value.font_px})))
        }).collect::<std::collections::BTreeMap<_,_>>();
        let marks=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let values=&cx.global::<twilight_ui::audit::NativeUiAudit>().values;
        Ok::<_,anyhow::Error>(json!({"styles":styles,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"scroll":-page.table_scroll.0.borrow().base_handle.offset().y.as_f32(),"limit":page.table_scroll.0.borrow().base_handle.max_offset().y.as_f32(),"selected":page.selection.selected_ranges,"album":page.model.selected_album,"artist":page.model.selected_artist,"sample":page.library_rows.as_ref().and_then(|s|s.sample.as_ref()).and_then(|s|s.lock().ok().map(|s|json!({"start":s.range.start,"end":s.range.end,"genres":s.genres,"quality":s.quality_label}))),"count":page.library_rows.as_ref().map(|r|r.total),"favorite":page.model.album_all_favorited,"message":page.model.album_action_message,"filter":page.model.album_view,"search":page.model.search_query,"textLayouts":values.iter().filter(|(k,_)|k.starts_with("album-")&&k.ends_with("-layout")).collect::<std::collections::BTreeMap<_,_>>(),"marks":marks.iter().filter(|(k,_)|k.starts_with("album-")||k.starts_with("sl-")||k.starts_with("library-")||k.starts_with("catalog-")||k.starts_with("dlg-")).collect::<std::collections::BTreeMap<_,_>>() }))
    })??;
    let value=json!({"name":name,"source":source,"native":native,"queue":queue(rt)?});
    fs::write(out.join(format!("{name}-receipt.json")),serde_json::to_vec_pretty(&value)?)?;Ok(value)
}
async fn route(h:H,key:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    route_count(h,key,12,cx).await
}
async fn route_count(h:H,key:&str,count:usize,cx:&mut AsyncApp)->anyhow::Result<()> {
    eprintln!("album-css: selecting albums");
    h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Shell(ShellAction::SelectPage("albums".into()))))?;frames(h,cx).await?;
    eprintln!("album-css: opening album {key}");
    h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::Local(LocalPagesAction::OpenAlbum(key.into()))))?;
    for _ in 0..20{frames(h,cx).await?;if h.update(cx,|app,_,cx|{let p=app.local_pages.read(cx);p.model.detail_section==LibraryDetailSection::AlbumDetail&&p.model.album_all_favorited.is_some()&&p.library_rows.as_ref().is_some_and(|r|r.total==count)})?{return Ok(());}}
    anyhow::bail!("album query/favorite scope did not settle")
}
async fn apply(h:H,project:WorkshopProject,album:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    eprintln!("album-css: opening appearance");
    h.update(cx,|app,_,cx|app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;frames(h,cx).await?;
    eprintln!("album-css: importing CSS");
    event(h,Event::WorkshopImported(Ok(project)),cx).await?;
    eprintln!("album-css: applying CSS");
    event(h,Event::WorkshopApply,cx).await?;route(h,album,cx).await
}
fn type_text(h:H,value:&str,cx:&mut AsyncApp)->anyhow::Result<()> {
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;for ch in value.chars(){let key=if ch==' '{"space".to_owned()}else{ch.to_ascii_lowercase().to_string()};let stroke=gpui::Keystroke{key,key_char:Some(ch.to_string()),modifiers:gpui::Modifiers::default()};w.dispatch_keystroke(stroke,cx);}Ok::<_,anyhow::Error>(())})??;Ok(())
}
async fn tone(h:H,dark:bool,cx:&mut AsyncApp)->anyhow::Result<()> {
    h.update(cx,|app,_,_|push_event(&app.event_queue,AppEvent::AppearanceDomainEvent(Event::SettingsCommand(AppearanceSettingsCommand::SetThemeMode(if dark{"dark"}else{"pureWhite"}.into())))))?;
    frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|_,_,cx|cx.global::<ActiveThemeState>().tone==twilight_theme::ThemeTone::Dark)?==dark,"album theme did not apply");
    Ok(())
}
fn track_payload(track:&serde_json::Value,path:&str)->String {
    let mut payload=track.clone();payload["filePath"]=path.into();payload.to_string()
}
pub(super) fn start(h:H,rt:Arc<TwilightRuntime>,out:PathBuf,done:Arc<Mutex<Option<anyhow::Result<()>>>>,cx:&mut App){
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move|cx|{
        let result=async{
            let input=PathBuf::from(std::env::var("TWILIGHT_GPUI_ALBUM_CSS_CASES")?);let fixture:serde_json::Value=serde_json::from_slice(&fs::read(&input)?)?;
            eprintln!("album-css: source loaded");
            let cases=fixture["records"].as_array().ok_or_else(||anyhow::anyhow!("album source cases absent"))?;
            let project=|key:&str|serde_json::from_value::<WorkshopProject>(fixture["projects"][key].clone());
            let mut rows=Vec::new();
            for (i,t) in fixture["tracks"].as_array().unwrap().iter().enumerate(){let id=t["id"].as_str().unwrap();let old=library::get_track_by_id(rt.app().db(),id)?.ok_or_else(||anyhow::anyhow!("seed {id} absent"))?;
                let source_payload_json=Some(track_payload(t,&old.portable_path));
                rows.push(library::TrackInput{id:id.into(),file_key:old.file_key,source:"local".into(),title:t["title"].as_str().unwrap().into(),artist:"Mira Chen".into(),album:"Glass Hours".into(),genre:"Ambient;Electronic".into(),release_date:Some("2020-05-12".into()),track_number:Some(i as i64+1),duration:old.duration,sample_rate:old.sample_rate,bits_per_sample:old.bits_per_sample,codec:old.codec,file_path:old.portable_path,cover_ref:t["cover"].as_str().map(str::to_owned),added_at:old.added_at,is_lossless:true,source_payload_json,..Default::default()});
            }
            library::commit_scanned_library(rt.app().db(),&[],&[],&rows)?;let album=library::get_track_by_id(rt.app().db(),"a1")?.unwrap().album_key;
            eprintln!("album-css: 12 album rows upserted");
            rt.app().update_settings(|s|s.track_activation_mode=twilight_core::TrackActivationMode::DoubleClick)?;
            let hwnd=h.update(cx,|_,w,_|{hidden(w)?;Ok::<_,anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)})??;
            h.update(cx,|app,_,cx|{app.set_active_tool(Some(TitleBarTool::Appearance),cx)})?;
            Box::pin(action(h,AppEvent::AppearanceTab(AppearanceWorkspaceTab::Workshop),cx)).await?;
            eprintln!("album-css: Workshop ready");
            let geometry=std::env::var_os("TWILIGHT_GPUI_ALBUM_GEOMETRY_REFRESH").is_some();
            let refresh=geometry||std::env::var_os("TWILIGHT_GPUI_ALBUM_VISUAL_REFRESH").is_some();
            let mut applied=String::new();let mut records=Vec::new();
            for case in cases.iter().filter(|case|if geometry{matches!(case["name"].as_str(),Some("album-baseline"|"album-authored"|"album-dark"|"album-container-640"|"album-container-760"|"album-container-1000"|"album-container-1180"|"album-container-1600"|"album-restored"))}else{!refresh||matches!(case["name"].as_str(),Some("album-baseline"|"album-normal"|"album-authored"|"album-dark"|"album-played"|"album-shuffled"|"album-container-640"|"album-container-760"|"album-container-1000"|"album-scrolled"|"album-row-hover"|"album-row-selected"|"album-filter"|"album-search"|"album-empty"|"album-restored"))}){
                let name=case["name"].as_str().unwrap();let key=case["projectKey"].as_str().unwrap();
                eprintln!("album-css: scene {name}");
                if applied!=key{apply(h,project(key)?,&album,cx).await?;applied=key.into();}
                if case["contract"].as_bool()==Some(true) {
                    let mut changed=Vec::new();
                    for (i,t) in case["fixtureTracks"].as_array().unwrap().iter().enumerate() {
                        let old=&rows[i];
                        changed.push(library::TrackInput {
                            artist:t["artist"].as_str().unwrap().into(),album:t["album"].as_str().unwrap().into(),
                            genre:t["genre"].as_str().unwrap_or("").into(),cover_ref:Some(t["cover"].as_str().unwrap_or("").into()),
                            source_payload_json:Some(track_payload(t,&old.file_path)),
                            ..old.clone()
                        });
                    }
                    library::commit_scanned_library(rt.app().db(),&[],&[],&changed)?;
                    rt.app().update_settings(|s|s.genre_separators=case["separators"].as_str().unwrap().into())?;
                    tone(h,case["dark"].as_bool()==Some(true),cx).await?;
                    let target=library::get_track_by_id(rt.app().db(),"a1")?.unwrap().album_key;
                    route_count(h,&target,case["expectedCount"].as_u64().unwrap() as usize,cx).await?;
                    h.update(cx,|app,w,cx|{app.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(gpui::point(px(0.),px(0.)));w.refresh();})?;
                    if name=="album-custom-genres" {
                        anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).model.album_detail_facts.as_ref().unwrap().genres.clone())?==["AC/DC","Ambient","Electronic","Jazz","Techno","Rock"],"production genre projection differs");
                    }
                    if name=="album-various-ep" {
                        anyhow::ensure!(h.update(cx,|app,_,cx|{let p=app.local_pages.read(cx);let a=p.model.selected_album.as_ref().unwrap();a.artist=="群星"&&!a.compilation&&a.track_count==2})?,"various-artists EP contract differs");
                    }
                }
                resize(h,hwnd,case["computed"]["viewport"][0].as_i64().unwrap() as i32,cx).await?;
                anyhow::ensure!(h.update(cx,|_,w,_|w.viewport_size().width.as_f32())?==case["computed"]["viewport"][0].as_f64().unwrap() as f32,"album viewport differs from source");
                if name == "album-sidebar" {
                    // The legacy image shows the global sidebar beside the album.
                    // Exercise that preference without comparing against the old layout.
                    let was_open = h.update(cx, |app, _, cx| app.shell.update(cx, |shell, cx| {
                        cx.notify();
                        std::mem::replace(&mut shell.model.menu_open, true)
                    }))?;
                    frames(h, cx).await?;
                    anyhow::ensure!(h.update(cx, |app, w, cx| {
                        let geometry = app.shell.read(cx)
                            .resolve_geometry_with_theme(ActiveThemeState::for_window(w, cx));
                        geometry.primary_navigation_rect.is_none()
                            && geometry.frame.content_left_padding == 0.0
                            && !cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("tb-menu")
                    })?, "album detail exposed the global sidebar");
                    h.update(cx, |app, _, cx| app.shell.update(cx, |shell, cx| {
                        shell.model.menu_open = was_open;
                        cx.notify();
                    }))?;
                    continue;
                }
                if geometry||name=="album-dark"||name=="album-favorited"||(refresh&&name=="album-played"){tone(h,name=="album-dark",cx).await?;}
                match name {
                    "album-favorited"=>{click(h,"sl-album-favorite",cx)?;for _ in 0..20{frames(h,cx).await?;if h.update(cx,|app,_,cx|app.local_pages.read(cx).model.album_all_favorited==Some(true))?{break;}}anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).model.album_all_favorited==Some(true))?,"favorite readback");},
                    "album-more"=>{click(h,"sl-album-favorite",cx)?;frames(h,cx).await?;click(h,"sl-album-more",cx)?;},
                    "album-played"=>{if !refresh{super::super::lyrics_settings_probe::key(h,"escape",cx)?;frames(h,cx).await?;}safe(&rt)?;click(h,"sl-album-play",cx)?;frames(h,cx).await?;safe(&rt)?;rt.app().playback().pause()?;anyhow::ensure!(queue(&rt)?["total"]==12,"play all scope");},
                    "album-shuffled"=>{safe(&rt)?;click(h,"sl-album-shuffle",cx)?;frames(h,cx).await?;safe(&rt)?;rt.app().playback().pause()?;anyhow::ensure!(queue(&rt)?["total"]==12,"shuffle scope");},
                    "album-playlist-draft"=>{click(h,"sl-album-create-playlist",cx)?;frames(h,cx).await?;click(h,"dlg-text-input",cx)?;type_text(h,"Glass Hours CSS",cx)?;},
                    "album-playlist-saved"=>{click(h,"dlg-confirm",cx)?;for _ in 0..20{frames(h,cx).await?;if h.update(cx,|app,_,cx|app.dialogs_host.read(cx).model.active_dialog.is_none())?{break;}}let playlist=personal::list_playlists(rt.app().db())?.into_iter().find(|p|p.name=="Glass Hours CSS").ok_or_else(||anyhow::anyhow!("created album playlist absent"))?;anyhow::ensure!(personal::get_playlist_items(rt.app().db(),&playlist.id)?.len()==12,"created album playlist count");},
                    "album-scrolled"=>{h.update(cx,|app,w,cx|{app.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(gpui::point(px(0.),px(-340.)));w.refresh();})?;},
                    "album-row-hover"=>{mouse(h,Some(1),false,false,cx)?;},
                    "album-row-selected"=>{mouse(h,Some(1),true,true,cx)?;},
                    "album-filter"=>{click(h,"sl-bulk-clear",cx)?;frames(h,cx).await?;click(h,"sl-album-filter",cx)?;},
                    "album-search"=>{click(h,"sl-album-filter",cx)?;frames(h,cx).await?;click(h,"sl-search",cx)?;type_text(h,"Daybreak",cx)?;},
                    "album-empty"=>{click(h,"sl-search",cx)?;super::super::lyrics_settings_probe::key(h,"ctrl-a",cx)?;type_text(h,"no-such-album-track",cx)?;},
                    "album-restored"=>{h.update(cx,|app,w,cx|{app.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(gpui::point(px(0.),px(0.)));w.refresh();})?;},
                    _=>{}
                }
                if name!="album-row-hover"{mouse(h,None,false,false,cx)?;}
                frames(h,cx).await?;
                if matches!(name,"album-search"|"album-empty"|"album-restored") {
                    anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).table_scroll.0.borrow().base_handle.offset().y.as_f32().abs()<1.)?,"{name}: query did not restore page top");
                    if name=="album-restored"{anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).people_search.is_none())?,"restored album retained people search");}
                }
                records.push(snap(h,&rt,&out,name,&case["computed"],cx)?);
                if name=="album-various-ep" {
                    click(h,"album-detail-artist",cx)?;frames(h,cx).await?;
                    anyhow::ensure!(h.update(cx,|app,_,cx|{let p=&app.local_pages.read(cx).model;p.detail_section==LibraryDetailSection::ArtistDetail&&p.selected_artist.as_ref().is_some_and(|a|a.name=="群星"&&a.track_count==0&&a.album_count==0)})?,"various-artists name did not open empty artist page");
                    records.push(snap(h,&rt,&out,"album-various-artist",&serde_json::Value::Null,cx)?);
                }
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":false,"records":records}))?)?;
            }
            if geometry {
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"source":input,"records":records,"geometryRefresh":true,"behaviorEvidence":"album-css-native-r7/receipt.json","backend":"bridge-pcm"}))?)?;
                h.update(cx,|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;return Ok::<_,anyhow::Error>(());
            }
            if refresh {
                h.update(cx,|app,w,cx|{app.local_pages.read(cx).table_scroll.scroll_to_item_strict(11,gpui::ScrollStrategy::Bottom);w.refresh();})?;
                frames(h,cx).await?;mouse(h,Some(11),true,false,cx)?;
                super::super::lyrics_settings_probe::key(h,"space",cx)?;frames(h,cx).await?;
                anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).selection.selected_count()==1)?,"refreshed album Space did not select last row");
                records.push(snap(h,&rt,&out,"album-last-selected",&serde_json::Value::Null,cx)?);
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"source":input,"records":records,"visualRefresh":true,"behaviorEvidence":"album-css-native-r7/receipt.json","searchRestoresTop":true,"staleSearchPanelCleared":true,"lastSelection":true,"backend":"bridge-pcm"}))?)?;
                h.update(cx,|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;return Ok::<_,anyhow::Error>(());
            }
            let last=personal::list_playlists(rt.app().db())?.into_iter().find(|p|p.name=="Glass Hours CSS").unwrap();
            let actions=verify_actions(h,&rt,&out,&album,&mut records,cx).await?;
            let long=verify_long_window(h,&rt,&out,&input,&rows[0],&mut records,cx).await?;
            fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"completed":true,"source":input,"records":records,"favoriteReadback":true,"playAllTotal":12,"shuffleTotal":12,"createdPlaylist":last,"actions":actions,"longWindow":long,"backend":"bridge-pcm"}))?)?;
            h.update(cx,|_,w,_|w.remove_window())?;rt.app().prepare_shutdown()?;Ok::<_,anyhow::Error>(())
        }.await;
        if result.is_err(){let _=shot(h,&out,"failure-album",cx);}*done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
    }).detach();
}
async fn verify_long_window(h:H,rt:&TwilightRuntime,out:&Path,input:&Path,base:&library::TrackInput,records:&mut Vec<serde_json::Value>,cx:&mut AsyncApp)->anyhow::Result<serde_json::Value> {
    let path=input.parent().unwrap().join("album-long-window.json");
    if !path.exists(){return Ok(serde_json::Value::Null)}
    let fixture:serde_json::Value=serde_json::from_slice(&fs::read(path)?)?;
    let directory=Path::new(&base.file_path).parent().unwrap().join("long-album");
    let rows=fixture["tracks"].as_array().unwrap().iter().map(|t|{
        let id=t["id"].as_str().unwrap();let path=directory.join(format!("{id}.wav")).to_string_lossy().to_string();
        library::TrackInput { id:id.into(),file_key:String::new(),file_path:path.clone(),title:t["title"].as_str().unwrap().into(),
            album:t["album"].as_str().unwrap().into(),genre:t["genre"].as_str().unwrap().into(),codec:t["format"].as_str().unwrap().into(),
            duration:60.,track_number:t["track"].as_i64(),source_payload_json:Some(track_payload(t,&path)),..base.clone() }
    }).collect::<Vec<_>>();
    library::commit_scanned_library(rt.app().db(),&[],&[],&rows)?;
    rt.app().update_settings(|s|s.genre_separators="|".into())?;
    let album=library::get_track_by_id(rt.app().db(),"long-0")?.unwrap().album_key;
    route_count(h,&album,402,cx).await?;
    for state in fixture["states"].as_array().unwrap() {
        let name=state["name"].as_str().unwrap();let offset=state["computed"]["scrollTop"].as_f64().unwrap() as f32;
        h.update(cx,|app,w,cx|{app.local_pages.read(cx).table_scroll.0.borrow().base_handle.set_offset(gpui::point(px(0.),px(-offset)));w.refresh();})?;
        frames(h,cx).await?;
        let expected=if offset>0.{vec!["AC/DC","Ambient","Jazz","Folk"]}else{vec!["AC/DC","Ambient","Electronic"]};
        let actual=h.update(cx,|app,_,cx|{let p=app.local_pages.read(cx);let a=p.model.selected_album.as_ref().unwrap();let sample=p.library_rows.as_ref().unwrap().sample.as_ref().unwrap().lock().unwrap();library::collect_album_genres(a.genre.as_deref(),sample.genres.iter().map(String::as_str),"|")})?;
        anyhow::ensure!(actual==expected,"{name}: loaded window genres differ: {actual:?}");
        records.push(snap(h,rt,out,name,&state["computed"],cx)?);
    }
    Ok(json!({"tracks":402,"realQueryWindow":true,"deepScroll":15393,"restored":true}))
}
async fn verify_actions(h:H,rt:&TwilightRuntime,out:&Path,album:&str,records:&mut Vec<serde_json::Value>,cx:&mut AsyncApp)->anyhow::Result<serde_json::Value>{
    let canonical=rt.local_album_members(album)?.1.summary["id"].as_str().unwrap().to_owned();
    let none=serde_json::Value::Null;
    h.update(cx,|app,w,cx|{app.local_pages.read(cx).table_scroll.scroll_to_item_strict(11,gpui::ScrollStrategy::Bottom);w.refresh();})?;
    frames(h,cx).await?;mouse(h,Some(11),true,false,cx)?;
    super::super::lyrics_settings_probe::key(h,"space",cx)?;frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).selection.selected_count()==1)?,"album Space did not select last row");
    records.push(snap(h,rt,out,"album-last-selected",&none,cx)?);
    super::super::lyrics_settings_probe::key(h,"space",cx)?;frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).selection.selected_count()==0)?,"album Space did not clear last row");
    safe(rt)?;super::super::lyrics_settings_probe::key(h,"enter",cx)?;
    for _ in 0..40{frames(h,cx).await?;if queue(rt)?["current"]=="a12"{break;}}
    safe(rt)?;rt.app().playback().pause()?;
    let last=queue(rt)?;
    anyhow::ensure!(last["current"]=="a12"&&last["index"]==11&&last["total"]==12,"album last-row Enter scope");
    anyhow::ensure!(last["ids"]==json!((1..=12).map(|i|format!("a{i}")).collect::<Vec<_>>()),"album row IDs changed order");
    records.push(snap(h,rt,out,"album-last-played",&none,cx)?);
    click(h,"catalog-top",cx)?;frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).table_scroll.0.borrow().base_handle.offset().y.as_f32().abs()<1.)?,"album Top did not reset page");
    records.push(snap(h,rt,out,"album-top",&none,cx)?);
    click(h,"catalog-locate",cx)?;frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|_,w,cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("library-row-11").and_then(|r|r.first()).is_some_and(|b|b[1]>=94.&&b[1]+b[3]<=w.viewport_size().height.as_f32()-110.))?,"album Locate did not reveal last row below sticky header");
    anyhow::ensure!(queue(rt)?==last,"album Locate changed queue");
    records.push(snap(h,rt,out,"album-locate",&none,cx)?);
    click(h,"catalog-top",cx)?;frames(h,cx).await?;
    click(h,"sl-album-more",cx)?;frames(h,cx).await?;
    click(h,"sl-album-versions",cx)?;frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|app,_,cx|app.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::MusicVersions))?,"album versions menu did not open");
    records.push(snap(h,rt,out,"album-versions",&none,cx)?);
    super::super::lyrics_settings_probe::key(h,"escape",cx)?;frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|app,_,cx|app.dialogs_host.read(cx).model.active_dialog.is_none())?,"album versions Escape did not dismiss");
    click(h,"album-detail-artist",cx)?;frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|app,_,cx|app.local_pages.read(cx).model.detail_section==LibraryDetailSection::ArtistDetail)?,"album artist did not navigate");
    records.push(snap(h,rt,out,"album-artist",&none,cx)?);
    h.update(cx,|_,w,cx|{
        hidden(w)?;
        let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("tb-back").and_then(|r|r.first()).copied().ok_or_else(||anyhow::anyhow!("album artist Back absent"))?;
        let position=gpui::point(px(b[0]+b[2]/2.),px(b[1]+b[3]/2.));
        w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position,..Default::default()}),cx);
        w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent{position,button:gpui::MouseButton::Left,click_count:1,..Default::default()}),cx);
        w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent{position,button:gpui::MouseButton::Left,click_count:1,..Default::default()}),cx);
        Ok::<_,anyhow::Error>(())
    })??;frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|app,_,cx|{let p=app.local_pages.read(cx);p.model.detail_section==LibraryDetailSection::AlbumDetail&&p.model.selected_album.as_ref().is_some_and(|a|a.id==canonical)})?,"artist Back did not restore album");
    records.push(snap(h,rt,out,"album-artist-back",&none,cx)?);
    click(h,"album-genre-0",cx)?;frames(h,cx).await?;
    anyhow::ensure!(h.update(cx,|app,_,cx|{let p=app.local_pages.read(cx);p.model.detail_section==LibraryDetailSection::GenreBrowse&&p.model.active_genre.as_deref()==Some("Ambient")})?,"album genre did not navigate");
    records.push(snap(h,rt,out,"album-genre",&none,cx)?);
    route(h,album,cx).await?;
    records.push(snap(h,rt,out,"album-actions-restored",&none,cx)?);
    Ok(json!({"spaceToggle":true,"lastRow":last,"topAndLocate":true,"versionsMenuEscape":true,"artistAndBack":true,"genre":true}))
}


