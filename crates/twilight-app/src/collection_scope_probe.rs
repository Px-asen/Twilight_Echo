//! Exercise the entity headers separately from the SongList rows in the same real window.
use super::*;
use twilight_core::PlaybackOrderMode as Mode;
use std::path::Path;

pub(in crate::app_controller::manual_members_probe) fn seed(rt:&TwilightRuntime,profile:&Path)->anyhow::Result<()> {
    let db=rt.app().db();let music=profile.join("music");
    let outside=profile.join("another-library-root");fs::create_dir_all(&outside)?;
    let path=outside.join("edition.wav");fs::hard_link(music.join("a1.wav"),&path)?;
    library::upsert_tracks(db,&[TrackInput{id:"counterexample-other-edition".into(),artist:"Other artist".into(),album:"Probe".into(),title:"ZZZ Extra 001".into(),source:"local".into(),file_path:path.to_string_lossy().into_owned(),cover_ref:Some("other-edition".into()),duration:183.,..Default::default()}])?;
    library::patch_track(db,"library-extra-002",&library::TrackPatch{title:Some("ZZZ Extra 001".into()),..Default::default()})?;
    Ok(())
}async fn visible(h:H,id:&str,c:&mut AsyncApp)->anyhow::Result<()> {
    wait(h,c,id,|a,cx|{
        let Some(b)=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get(id).and_then(|v|v.first())else{return false};
        let y=b[1]+b[3]*0.5;
        if (40.0..633.0).contains(&y){return true}
        let scroll=a.local_pages.read(cx).table_scroll.0.borrow().base_handle.clone();
        let o=scroll.offset();scroll.set_offset(point(o.x,o.y-px(y-358.)));false
    }).await
}
async fn click(h:H,id:&str,c:&mut AsyncApp)->anyhow::Result<()> {visible(h,id,c).await?;hit(h,id,MouseButton::Left,c).await}
fn order(rt:&TwilightRuntime)->anyhow::Result<Vec<String>>{
    let q=rt.app().playback().snapshot().window.unwrap().queue;
    let mut rows=Vec::new();
    for i in (0..q.total).step_by(200){rows.extend(db::queue::read_queue_page(rt.app().db(),&q.id,i,200)?.items);}
    rows.sort_by_key(|r|r.original_position);Ok(rows.into_iter().map(|r|r.track_id).collect())
}
fn capture_order(h:H,c:&mut AsyncApp)->anyhow::Result<Vec<String>>{
    h.update(c,|a,_,cx|{let src=a.local_pages.read(cx).library_rows.as_ref().unwrap();
        (src.read)(0..src.total).map(|rows|rows.into_iter().map(|(_,r)|r.id).collect()).map_err(|_|anyhow::anyhow!("cannot read displayed table"))})?
}
async fn play(h:H,rt:&TwilightRuntime,using:&str,mode:Mode,total:usize,c:&mut AsyncApp)->anyhow::Result<String>{
    let pb=rt.app().playback();let old=pb.snapshot().window.unwrap().queue.id;
    click(h,using,c).await?;
    if using.starts_with("sl-row-"){keys(h,"enter",None,c)?;}
    wait(h,c,using,|_,_|{let s=pb.snapshot();s.play_mode==mode && s.window.is_some_and(|w|w.queue.id!=old&& w.queue.total==total)}).await?;
    let id=pb.snapshot().window.unwrap().current.unwrap().track_id;pb.pause()?;Ok(id)
}
pub(in crate::app_controller::manual_members_probe) async fn run(h:H,out:&Path,rt:&Arc<TwilightRuntime>,c:&mut AsyncApp)->anyhow::Result<()>{
    let db=rt.app().db();let pb=rt.app().playback();
    h.update(c,|a,w,cx|{crate::capture::present_motion_fixture(w,1264.,727.)?;a.open_artist_by_name("Mira Chen".into(),cx);Ok::<_,anyhow::Error>(())})??;
    crate::app_controller::navigation_motion_probe::resize(h,1264.,727.,c).await?;
    if h.update(c,|a,_,cx|a.shell.read(cx).model.menu_open)?{hit(h,"tb-menu",MouseButton::Left,c).await?}
    click(h,"artist-tab-2",c).await?;
    wait(h,c,"artist repertoire",|a,cx|a.local_pages.read(cx).artist_track_section && a.local_pages.read(cx).library_rows.as_ref().is_some_and(|s|s.total==212)).await?;
    let all=capture_order(h,c)?;let first=all[0].clone();
    click(h,"sl-search",c).await?;keys(h,"a",Some("ZZZ Extra"),c)?;
    wait(h,c,"207 filtered artist rows",|a,cx|a.local_pages.read(cx).library_rows.as_ref().is_some_and(|s|s.total==207)).await?;
    let displayed=capture_order(h,c)?;anyhow::ensure!(displayed.iter().all(|i|i.starts_with("library-extra-")));
    let selected=play(h,rt,"sl-row-2",Mode::ListLoop,207,c).await?;
    anyhow::ensure!(selected==displayed[2]&&order(rt)?==displayed,"row activation lost source identity/order or mode");
    click(h,"sl-row-0",c).await?;keys(h,"space",None,c)?;
    wait(h,c,"artist row Space",|a,cx|a.local_pages.read(cx).selection.selected_count()==1).await?;
    keys(h,"ctrl-a",None,c)?;wait(h,c,"artist select all",|a,cx|a.local_pages.read(cx).selection.selected_count()==207).await?;
    visible(h,"sl-row-0",c).await?;context(h,c).await?;photo(h,c,out,"artist-filtered-selected")?;
    let agg=personal::list_playlists(db)?.into_iter().find(|v|v.name=="已有聚合").unwrap().id;
    action(h,&format!("library:aggregate:{agg}"),c).await?;
    wait(h,c,"207 appended",|_,_|personal::get_playlist_items(db,&agg).is_ok_and(|r|r.len()==207)).await?;
    anyhow::ensure!(personal::get_playlist_items(db,&agg)?.into_iter().map(|r|r.track_id).collect::<Vec<_>>()==displayed);
    // Unlike activating a filtered row, the hero always targets the full artist.
    let picked=play(h,rt,"artist-play-all",Mode::ListLoop,212,c).await?;anyhow::ensure!(picked==first&&order(rt)?==all);
    let mut random=Vec::new();for _ in 0..3{random.push(play(h,rt,"artist-shuffle",Mode::Shuffle,212,c).await?);anyhow::ensure!(order(rt)?==all);if random.last()!=Some(&first){break}}
    anyhow::ensure!(random.iter().any(|id|id!=&first),"shuffle repeatedly pinned the first displayed song");photo(h,c,out,"artist-header")?;
    pb.set_play_mode(Mode::Repeat)?;
    let album=db::library::get_track_by_id(db,&displayed[0])?.unwrap();
    h.update(c,|a,_,cx|a.open_history_folder(Some(album.dir_path.clone()),true,cx))?;
    wait(h,c,"folder scope",|a,cx|a.local_pages.read(cx).model.curation.active_folder.is_some()&&a.local_pages.read(cx).library_rows.as_ref().is_some_and(|s|s.total>=207)).await?;
    click(h,"sl-search",c).await?;keys(h,"a",Some("ZZZ Extra"),c)?;
    wait(h,c,"filtered folder",|a,cx|a.local_pages.read(cx).library_rows.as_ref().is_some_and(|s|s.total==207)).await?;
    let folder=capture_order(h,c)?;let folder_id=play(h,rt,"sl-row-1",Mode::Repeat,207,c).await?;
    anyhow::ensure!(folder_id==folder[1]&&order(rt)?==folder);photo(h,c,out,"folder-playing")?;
    h.update(c,|a,_,cx|a.handle_local_action(LocalPagesAction::OpenAlbum(album.album_key.clone()),cx))?;
    wait(h,c,"album membership",|a,cx|a.local_pages.read(cx).model.detail_section==LibraryDetailSection::AlbumDetail && a.local_pages.read(cx).library_rows.as_ref().is_some_and(|s|s.total>=207)).await?;
    let album_order=capture_order(h,c)?;let n=album_order.len();
    anyhow::ensure!(n==207 && !album_order.iter().any(|id|id=="counterexample-other-edition"),"homonymous album leaked");let id=play(h,rt,"sl-row-1",Mode::Repeat,n,c).await?;anyhow::ensure!(id==album_order[1]&&order(rt)?==album_order);
    photo(h,c,out,"album-playing")?;
    // The source version document can change with no library revision bump while the picker is open.
    visible(h,"sl-row-0",c).await?;context(h,c).await?;
    db::personal::upsert_app_kv_domain(db,"core:versions",1,"{}")?;
    action(h,"library:aggregate-create",c).await?;wait(h,c,"album aggregate modal",|a,cx|a.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::PlaylistAction)).await?;
    click(h,"dlg-text-input",c).await?;keys(h,"a",Some("过期收藏"),c)?;
    wait(h,c,"committed draft text",|a,cx|a.dialogs_host.read(cx).model.playlist_name_input=="过期收藏").await?;
    photo(h,c,out,"stale-before-confirm")?;
    let diagnostic=|a:&TwilightDesktopApp,cx:&App|{let d=&a.dialogs_host.read(cx).model;json!({"active":format!("{:?}",d.active_dialog),"mode":format!("{:?}",d.playlist_dialog_mode),"name":d.playlist_name_input,"error":d.playlist_dialog_error,"pending":d.playlist_save_pending})};
    hit(h,"dlg-confirm",MouseButton::Left,c).await?;
    fs::write(out.join("confirm-state.json"),serde_json::to_vec_pretty(&h.update(c,|a,_,cx|diagnostic(a,cx))?)?)?;
    wait(h,c,"stale album version rejected",|a,cx|!a.dialogs_host.read(cx).model.playlist_dialog_error.is_empty()).await?;
    let error=h.update(c,|a,_,cx|a.dialogs_host.read(cx).model.playlist_dialog_error.clone())?;
    anyhow::ensure!(error.contains("版本")&&!personal::list_playlists(db)?.iter().any(|p|p.name=="过期收藏"),"{error}");
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"artist":{"displayed":displayed,"activated":selected,"appended":207,"headerTotal":all.len(),"allStart":picked,"randomStart":random},"album":{"order":album_order,"staleVersion":error},"folder":{"order":folder,"activated":folder_id},"output":"memory bridge"}))?)?;Ok(())
}
