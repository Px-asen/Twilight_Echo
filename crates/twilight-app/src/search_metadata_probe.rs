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
    fs::write(dir.join("plugin.json"), json!({"id":"com.example.search-credit","name":"Offline credits","version":"1.0.0","description":"Offline source identity fixture","author":"Test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}).to_string())?;
    fs::write(dir.join("index.js"),r#"module.exports={async activate(ctx){
      const song={id:'credit-room:one',source:'credit-room',title:'Twin Credit',artist:'Alex / Alex',artists:[{id:'wrong',name:'Alex'},{id:'right',name:'Alex'}],album:'First Light',albumId:'release-right',duration:24};
      await ctx.twilight.mediaProviders.register({id:'credit-room',name:'Offline credits',capabilities:['search'],
        async searchSongs(q){return q==='Twin Credit'?{items:[song],total:1}:{items:[],total:0}},
        async searchArtists(){return {items:[{id:'wrong',name:'Alex'},{id:'right',name:'Alex'}],total:2}},
        async fetchArtistTopSongs(id){return [{...song,id:'credit-room:artist',title:'Artist '+id}]},
        async fetchAlbumTracks(id){return [{...song,id:'credit-room:album',title:'Album '+id}]}
      })
    }}"#)?;
    rt.initialize_async().await?;
    let preview=rt.preview_dev_dir_install(&dir).await?;
    anyhow::ensure!(preview.plugin_id=="com.example.search-credit" && !preview.built_in_blocked && preview.permissions==["network"]);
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
