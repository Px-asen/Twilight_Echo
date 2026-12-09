//! Compare paired real and missing artwork for every native classification card.
use super::*;
use gpui::*;
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct Track{ id:String,title:String,artist:String,album:String,album_id:String,file_path:String,cover:Option<String>,duration:f64,added_at:i64 }
pub(super) fn seed(rt:&TwilightRuntime)->anyhow::Result<()>{
    let file=std::env::var_os("TWILIGHT_GPUI_COLLECTION_COVER_FIXTURE").ok_or_else(||anyhow::anyhow!("paired artwork fixture required"))?;
    let tracks:Vec<Track>=serde_json::from_slice(&fs::read(file)?)?;
    anyhow::ensure!(tracks.len()==2&&tracks[0].cover.is_none()&&tracks[1].cover.as_ref().is_some_and(|s|Path::new(s).is_file()));
    let rows=tracks.into_iter().map(|t|TrackInput{id:t.id,title:t.title,artist:t.artist,album:t.album,album_id:Some(t.album_id),file_path:t.file_path,
        cover_ref:t.cover,duration:t.duration,added_at:t.added_at,source:"local".into(),codec:"FLAC".into(),..Default::default()}).collect::<Vec<_>>();
    upsert_tracks(rt.app().db(),&rows)?;Ok(())
}
pub(super) async fn run(h:H,out:&Path,cx:&mut AsyncApp)->anyhow::Result<()>{
    h.update(cx,|_,w,_|crate::capture::present_motion_fixture(w,1264.,850.))??;
    super::super::navigation_motion_probe::resize(h,1264.,850.,cx).await?;
    history::draw(h,cx).await?;
    if h.update(cx,|a,_,cx|a.shell.read(cx).model.menu_open)?{history::click(h,"tb-menu",cx)?;history::draw(h,cx).await?;}
    let mut cases=serde_json::Map::new();
    for (route,prefix) in [("albums","sl-open-album:"),("artists","sl-artist-card-"),("folders","sl-folder-card-")]{
        h.update(cx,|a,_,cx|a.navigate_to_page(route,cx))?;
        let mut rows=vec![];
        for _ in 0..35{history::draw(h,cx).await?;rows=h.update(cx,|a,_,cx|{
            let m=&a.local_pages.read(cx).model;
            if route=="folders"{m.curation.folders.iter().map(|r|(r.name.clone(),r.cover_url.clone())).collect()}
            else if let Some(g)=m.collection_grid.as_ref().filter(|g|!g.loading&&g.kind.key()==route){
                if route=="albums"{g.albums.iter().map(|r|(r.title.clone(),r.cover_url.clone())).collect()}
                else{g.artists.iter().map(|r|(r.name.clone(),r.cover_url.clone())).collect()}
            }else{vec![]}
        })?;if rows.len()==2{break}}
        anyhow::ensure!(rows.len()==2&&rows[0].1.is_none()&&rows[1].1.is_some(),"paired {route} source projection: {rows:?}");
        cx.background_executor().timer(Duration::from_millis(400)).await;history::draw(h,cx).await?;
        let receipt=cx.update_window(h.into(),|_,w,cx|{
            let mut rects=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter()
                .filter(|(k,_)|k.starts_with(prefix)).filter_map(|(_,bs)|bs.first().copied()).collect::<Vec<_>>();
            rects.sort_by(|a,b|a[0].total_cmp(&b[0]));
            anyhow::ensure!(rects.len()==2,"expected two visible {route} cards, got {rects:?}");
            let image=w.render_to_image()?;image.save(out.join(format!("{route}.png")))?;
            Ok::<_,anyhow::Error>(json!({"rows":rows,"cardRects":rects,"viewportWidth":f32::from(w.viewport_size().width),"imageWidth":image.width(),"visible":true,"foreground":false}))
        })??;
        cases.insert(route.into(),receipt);
    }
    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"complete":true,"cases":cases}))?)?;Ok(())
}
