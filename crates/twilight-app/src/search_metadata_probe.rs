//! Exercise real source-scoped metadata navigation without a public account.
use super::*;

pub(super) async fn catalog_pointer(h:H,c:&mut AsyncApp,out:&Path)->anyhow::Result<()> {
    h.update(c,|a,_,cx|a.navigate_to_page("allSongs",cx))?;
    ready(h,c,"catalog",|s|s["page"]=="allSongs" && s["rows"].as_u64().is_some_and(|n|n>1)).await?;
    settle(c,420).await;
    let queue=h.update(c,|a,_,_|a.runtime.as_ref().unwrap().app().playback().snapshot().window.map(|w|w.queue))?;
    let selected=|c:&mut AsyncApp|h.update(c,|a,_,cx|a.local_pages.read(cx).selection.selected_count());
    for cancel in [true,false] {
        let b=rect(h,"sl-row-1",c)?;
        let p=point(px(b[0]+8.),px(b[1]+b[3]*0.5));
        let m=Modifiers{control:true,..Default::default()};
        c.update_window(h.into(),|_,w,cx|{
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:p,..Default::default()}),cx);
            w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position:p,button:MouseButton::Left,click_count:1,modifiers:m,..Default::default()}),cx);
        })?;
        settle(c,140).await;draw(h,c)?;anyhow::ensure!(selected(c)?==0,"catalog activated on press");
        let to=if cancel{point(px(200.),px(18.))}else{p};
        c.update_window(h.into(),|_,w,cx|{
            if cancel {w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:to,pressed_button:Some(MouseButton::Left),modifiers:m,..Default::default()}),cx);}
            w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position:to,button:MouseButton::Left,click_count:1,modifiers:m,..Default::default()}),cx);
        })?;
        settle(c,140).await;draw(h,c)?;
        anyhow::ensure!(selected(c)?==usize::from(!cancel),"canceled or completed catalog click selected the wrong count");
    }
    anyhow::ensure!(h.update(c,|a,_,cx|a.local_pages.read(cx).selection.is_selected(1))?);
    key(h,"space",c)?;settle(c,140).await;draw(h,c)?;anyhow::ensure!(selected(c)?==0,"catalog row did not keep focus");
    let after=h.update(c,|a,_,_|a.runtime.as_ref().unwrap().app().playback().snapshot().window.map(|w|w.queue))?;
    anyhow::ensure!(after==queue);screenshot(h,c,out,"catalog-after-release")?;
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"ordinaryRowWaitsForRelease":true,"releaseOutsideCanceled":true,"selectedCorrectRow":true,"focusedSpaceTogglesOnce":true,"queueUnchanged":true}))?)?;
    Ok(())
}

pub(super) async fn seed(rt: &Arc<TwilightRuntime>, profile: &Path) -> anyhow::Result<()> {
    let dir=profile.join("credit-fixture");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("plugin.json"), json!({"id":"com.example.search-credit","name":"Offline credits","version":"1.0.0","description":"Offline source identity fixture","author":"Test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network","library:read"]}).to_string())?;
    fs::write(dir.join("index.js"),r#"module.exports={async activate(ctx){
      const song={id:'credit-room:one',source:'credit-room',title:'Twin Credit',artist:'Alex / Alex',artists:[{id:'wrong',name:'Alex'},{id:'right',name:'Alex'}],album:'First Light',albumId:'release-right',duration:24};
      const legacy={...song,id:'credit-room:legacy',title:'Legacy release',artist:'Guest',artists:[{id:'restored-guest',name:'Guest'}],albumId:73};
      await ctx.twilight.mediaProviders.register({id:'credit-room',name:'Offline credits',capabilities:['search','library'],
        async fetchUserLibrary(){return {playlists:[]}},
        async searchSongs(q){const items=q==='Twin Credit'?[song]:q==='Legacy release'?[{...legacy,id:'credit-room:wrong',albumId:'wrong'},legacy]:q==='Missing album'?[{...song,title:q,id:'different'}]:[];return {items,total:items.length}},
        async searchArtists(q){if(q==='Guest')return {items:[{id:'maybe',name:'Guest'},...Array.from({length:7},(_,i)=>({id:'band-'+i,name:'Guest Band '+i}))],total:9};
          return {items:[{id:'wrong',name:'Alex'},{id:'right',name:'Alex'}],total:2}},
        async fetchArtistTopSongs(id){return [{...song,id:'credit-room:artist',title:'Artist '+id}]},
        async fetchAlbumTracks(id){return [{...song,id:'credit-room:album',title:'Album '+id}]}
      })
    }}"#)?;
    rt.initialize_async().await?;
    let preview=rt.preview_dev_dir_install(&dir).await?;
    anyhow::ensure!(preview.plugin_id=="com.example.search-credit" && !preview.built_in_blocked && preview.permissions.len()==2
        && ["network","library:read"].iter().all(|p|preview.permissions.iter().any(|v|v.as_str()==*p)));
    rt.install_dev_directory_confirmed(&dir,true).await?;
    Ok(())
}

pub(super) async fn run(h:H,c:&mut AsyncApp,out:&Path)->anyhow::Result<()> {
    query(h,c,"Twin Credit").await?;
    let origin=h.update(c,|a,_,_|a.shared.lock().unwrap().streaming.clone())?;
    let meta=&origin.search_status.metadata_links[&origin.search_tracks[0].id];
    anyhow::ensure!(meta.artists.len()==2 && meta.artists[1].id.as_deref()==Some("right") && meta.artists[1].enabled && meta.album,"source did not publish usable recording credits: {meta:?}");
    let queue=h.update(c,|a,_,_|a.runtime.as_ref().unwrap().app().playback().snapshot().window.map(|w|w.queue))?;
    for (target,expected,name) in [("search-artist-0-1","Artist right","second-credit"),("search-album-0","Album release-right","release")] {
        pointer(h,target,true,c)?;
        for _ in 0..120 {
            let done=h.update(c,|a,_,_|{let s=a.shared.lock().unwrap();!s.streaming.search_loading && s.streaming.search_tracks.first().is_some_and(|row|row.title==expected)})?;
            if done{break;} settle(c,40).await;draw(h,c)?;
        }
        let (detail,rows,error)=h.update(c,|a,_,_|{let s=a.shared.lock().unwrap();(a.search_detail.as_ref().map(|d|d.item.clone()),s.streaming.search_tracks.clone(),s.streaming.search_error.clone().or(s.streaming.search_status.action_error.clone()))})?;
        anyhow::ensure!(rows.first().is_some_and(|r|r.title==expected) && detail.as_ref().is_some_and(|d|d["providerId"]=="credit-room"),"{target}: {detail:?} / {rows:?} / {error:?}");
        screenshot(h,c,out,name)?;
        fs::write(out.join(format!("{name}-identity.json")),serde_json::to_vec_pretty(&detail)?)?;
        pointer(h,"tb-back",true,c)?;
        // The original query and kind intentionally remain visible in detail.
        // Wait for the Back action to restore the underlying recording rows.
        for _ in 0..100 {
            let returned=h.update(c,|a,_,_|{let s=a.shared.lock().unwrap();s.streaming.search_status.detail.is_none() && !s.streaming.search_loading})?;
            if returned{break;} settle(c,40).await; draw(h,c)?;
        }
        let restored=h.update(c,|a,_,_|a.shared.lock().unwrap().streaming.clone())?;
        let checks=json!({"detailClosed":restored.search_status.detail.is_none(),"rows":restored.search_tracks==origin.search_tracks,"links":restored.search_status.metadata_links==origin.search_status.metadata_links,"source":restored.search_source_filter==origin.search_source_filter,"offset":restored.search_status.offset==origin.search_status.offset,"query":restored.search_query==origin.search_query,"kind":restored.search_kind==origin.search_kind});
        fs::write(out.join(format!("{name}-back.json")),serde_json::to_vec_pretty(&checks)?)?;
        anyhow::ensure!(checks.as_object().unwrap().values().all(|v|*v==true),"Back failed to restore source results: {checks}");
    }
    let after=h.update(c,|a,_,_|a.runtime.as_ref().unwrap().app().playback().snapshot().window.map(|w|w.queue))?;
    anyhow::ensure!(queue==after);
    screenshot(h,c,out,"restored")?;
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"secondCredit":"right","album":"release-right","source":"credit-room","originalQueryAndRowsRestored":true,"queueUnchanged":true}))?)?;
    Ok(())
}

pub(super) fn seed_recent(rt:&Arc<TwilightRuntime>)->anyhow::Result<()> {
    use twilight_core::analytics::{ListeningEventInput,ListeningStatsService};
    use twilight_core::twilight_db::library::{upsert_tracks, TrackInput};
    use twilight_core::twilight_db::personal::{upsert_playlist, PlaylistItemInput};
    let stats=ListeningStatsService::new(rt.app().db().clone());
    upsert_tracks(rt.app().db(), &[TrackInput {
        id: "local-duet".into(), source: "local".into(), title: "Local duet".into(),
        artist: "Guest & A&B".into(), album: "Local credits".into(),
        source_payload_json: Some(json!({"artists":[{"name":"Guest"},{"name":"A&B"}]}).to_string()),
        ..Default::default()
    }])?;
    for (slot,track) in [
        json!({"source":"credit-room","id":"credit-room:one","title":"Twin Credit","artist":"Alex / Alex","artists":[{"name":"Alex","id":"wrong"},{"name":"Alex","id":"right"}],"album":"First Light","albumId":"release-right","duration":22}),
        json!({"source":"credit-room","id":"credit-room:legacy","title":"Legacy release","artist":"Guest","album":"First Light","duration":22}),
        json!({"source":"credit-room","id":"credit-room:gone","title":"Missing album","artist":"Guest","album":"First Light","duration":22}),
        json!({"source":"local","id":"local-duet","title":"Local duet","artist":"Old credit"}),
    ].into_iter().enumerate(){
        let id=track["id"].as_str().unwrap();
        stats.record_playback_event(&ListeningEventInput{
            stat_key:id.into(),title:track["title"].as_str().unwrap().into(),artist:track["artist"].as_str().unwrap().into(),
            day_key:None,delta_seconds:22.,delta_plays:1,delta_skips:0,delta_completions:1,
            played_at_ms:Some(now_epoch_ms()-(slot as i64)*60_000),cover:None,cover_source:None,
        },track["source"].as_str().unwrap(),id,Some(&track.to_string()))?;
        if slot==0 {
            upsert_playlist(rt.app().db(),"offline-credits","Credits fixture","manual","",None,false,None,None,&[
                PlaylistItemInput {entry_id:Some("first-credit".into()),track_id:id.into(),source:"credit-room".into(),file_path:String::new(),snapshot_json:Some(track.to_string()),added_at:1}
            ])?;
        }
    }
    Ok(())
}

async fn open_credit(h:H,c:&mut AsyncApp,link:&str,kind:&str,id:Value,title:&str)->anyhow::Result<()> {
    pointer(h,link,true,c)?;
    for _ in 0..120 {
        draw(h,c)?;
        if h.update(c,|a,_,_|a.search_detail.as_ref().is_some_and(|d|d.item["kind"]==kind && d.item["id"]==id))? {break}
        settle(c,40).await;
    }
    let (entity,first,err)=h.update(c,|a,_,_|{
        let s=a.shared.lock().unwrap();
        (a.search_detail.as_ref().map(|d|d.item.clone()),s.streaming.search_tracks.first().map(|r|r.title.clone()),s.streaming.search_error.clone())
    })?;
    anyhow::ensure!(entity.as_ref().is_some_and(|t|t["providerId"]=="credit-room" && t["kind"]==kind && t["id"]==id) && first.as_deref()==Some(title),"{link}: {entity:?}, {first:?}, {err:?}");
    Ok(())
}

pub(super) async fn run_recent(h:H,c:&mut AsyncApp,out:&Path)->anyhow::Result<()> {
    let queue=h.update(c,|a,_,_|a.runtime.as_ref().unwrap().app().playback().snapshot().window.map(|w|w.queue))?;
    h.update(c,|a,_,cx|a.navigate_to_page("recent",cx))?;
    let recent=|c:&mut AsyncApp|h.update(c,|a,_,cx|a.provider_library.read(cx).observed());
    for _ in 0..120 {draw(h,c)?;if recent(c)?["busy"]==false && rect(h,"ncm-recent-source",c).is_ok(){break} settle(c,40).await;}
    pointer(h,"ncm-recent-source",true,c)?;settle(c,180).await;draw(h,c)?;
    pointer(h,"ncm-recent-credit-room",true,c)?;
    let scoped=|s:&Value|s["busy"]==false && s["filtered"]==3 && s["sections"]["songs"].as_str().is_some_and(|v|v.contains("credit-room"));
    for (link,kind,id,title) in [
        ("stream-row-artist-0-1","artists",json!("right"),"Artist right"),
        ("stream-row-album-0","albums",json!("release-right"),"Album release-right"),
        ("stream-row-artist-1-0","artists",json!("restored-guest"),"Artist restored-guest"),
        ("stream-row-album-1","albums",json!(73),"Album 73"),
    ]{
        for _ in 0..120 {draw(h,c)?; if scoped(&recent(c)?){break} settle(c,40).await;}
        anyhow::ensure!(scoped(&recent(c)?),"did not return to the filtered recent list: {}",recent(c)?);
        open_credit(h,c,link,kind,id,title).await?;
        ready(h,c,"online credit page settled",|s|s["page"]=="search" && s["motion"]["moving"]==false).await?;
        screenshot(h,c,out,&format!("recent-{link}"))?;
        pointer(h,"tb-back",true,c)?;
    }
    for _ in 0..120 {draw(h,c)?;if scoped(&recent(c)?){break}settle(c,40).await;}
    pointer(h,"stream-row-album-2",true,c)?;
    for _ in 0..120 {draw(h,c)?;if recent(c)?["actions"]["recentStatus"].as_str().is_some_and(|s|s.contains("未提供")){break}settle(c,40).await;}
    anyhow::ensure!(scoped(&recent(c)?) && recent(c)?["actions"]["recentStatus"].as_str().is_some_and(|s|s.contains("专辑标识")),"missing ID opened another recording or lost its source: {}",recent(c)?);
    screenshot(h,c,out,"recent-missing-id")?;
    pointer(h,"stream-row-artist-2-0",true,c)?;
    for _ in 0..120 {draw(h,c)?;if recent(c)?["actions"]["recentStatus"].as_str().is_some_and(|s|s.contains("未能确认歌手")){break}settle(c,40).await;}
    anyhow::ensure!(scoped(&recent(c)?) && recent(c)?["actions"]["recentStatus"].as_str().is_some_and(|s|s.contains("未能确认歌手")),"a partial artist search was trusted: {}",recent(c)?);
    pointer(h,"ncm-recent-source",true,c)?;settle(c,180).await;draw(h,c)?;
    pointer(h,"ncm-recent-local",true,c)?;
    for _ in 0..120 {
        draw(h,c)?;
        let s=recent(c)?;
        if s["busy"]==false && s["filtered"]==1 && rect(h,"stream-row-artist-0-1",c).is_ok(){break}
        settle(c,40).await;
    }
    pointer(h,"stream-row-artist-0-1",true,c)?;
    ready(h,c,"second indexed local credit",|s|s["page"]=="artists" && s["detailTitle"]=="A&B" && s["motion"]["moving"]==false).await?;
    let local_artist=h.update(c,|a,_,cx|a.local_pages.read(cx).model.selected_artist.as_ref()
        .map(|a|json!({"key":a.id,"name":a.name,"tracks":a.track_count})))?;
    anyhow::ensure!(local_artist.as_ref().is_some_and(|a|a["tracks"]==1));
    screenshot(h,c,out,"recent-local-band")?;
    h.update(c,|a,_,cx|{
        a.navigate_to_page("allSongs",cx);
        if !a.local_pages.read(cx).model.online_search_enabled {
            a.handle_local_action(LocalPagesAction::ToggleOnlineSearch,cx);
        }
        a.handle_local_action(LocalPagesAction::SetSearchQuery("Twin Credit".into()),cx);
    })?;
    ready(h,c,"online catalog row",|s|s["page"]=="allSongs" && s["rows"]==1 && s["motion"]["moving"]==false).await?;
    open_credit(h,c,"sl-row-0-album","albums",json!("release-right"),"Album release-right").await?;
    pointer(h,"tb-back",true,c)?;
    ready(h,c,"return to online catalog",|s|s["page"]=="allSongs" && s["rows"]==1).await?;
    h.update(c,|a,_,cx|{
        a.navigate_to_page("playlists",cx);
        a.open_saved_playlist("offline-credits".into(),true,cx);
    })?;
    ready(h,c,"online playlist row",|s|s["page"]=="playlists" && s["detailSection"]=="PlaylistDetail" && s["rows"]==1 && s["motion"]["moving"]==false).await?;
    open_credit(h,c,"sl-row-0-artist","artists",json!("wrong"),"Artist wrong").await?;
    pointer(h,"tb-back",true,c)?;
    ready(h,c,"return to online playlist",|s|s["page"]=="playlists" && s["detailSection"]=="PlaylistDetail" && s["rows"]==1).await?;
    let after=h.update(c,|a,_,_|a.runtime.as_ref().unwrap().app().playback().snapshot().window.map(|w|w.queue))?;
    anyhow::ensure!(after==queue,"metadata navigation changed the queue");
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"recordedSource":"credit-room","secondCredit":"right","storedRelease":"release-right","recoveredCredit":"restored-guest","recoveredRelease":73,"unrelatedRecordingRejected":true,"partialArtistSearchRejected":true,"sourceFilterRestored":true,"catalogAlbumOpened":true,"playlistArtistOpened":true,"localSecondCredit":local_artist,"queueUnchanged":true}))?)?;
    Ok(())
}
