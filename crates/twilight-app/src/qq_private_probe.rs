//! One read-only QQ shelf, backed by its already authorized offline account and real original package.
use super::*;
async fn dataset(rt: &Arc<TwilightRuntime>, cx: &mut AsyncApp) -> Result<Value> {
    let runtime = rt.clone();
    Ok(gpui_tokio::Tokio::spawn(cx,async move{
  let mgr=runtime.plugin_manager();let pkg="com.twilightecho.provider.qqmusic";
  let reg=mgr.list_providers_in_registration_order().await.into_iter().find(|r|r.id=="qq"&&r.plugin_id==pkg).ok_or_else(||anyhow::anyhow!("missing pinned QQ"))?;
  let mutable=reg.supported_methods.iter().any(|m|matches!(m.as_str(),"likeTrack"|"unlikeTrack"|"likeSong"|"setTrackLiked"));
  let session=mgr.invoke_provider(pkg,"qq","checkLogin",&[],None).await?;ensure!(session["loggedIn"]==true&&session["profile"]["nickname"]=="海风收藏家","previously authorized test account required");
  let lib=mgr.invoke_provider(pkg,"qq","fetchUserLibrary",&[true.into()],None).await?;
  let likes=mgr.invoke_provider(pkg,"qq","fetchPlaylistTracks",&["liked".into(),true.into()],None).await?;
  let main=mgr.invoke_provider(pkg,"qq","fetchPlaylistTracks",&["7001".into(),true.into()],None).await?;
  let rows=|v:&Value|v.as_array().unwrap().iter().map(|r|json!([r["id"],r["title"],r["artist"]])).collect::<Vec<_>>();
  Ok::<Value,anyhow::Error>(json!({"account":session["profile"]["userId"],"sourceCanLike":mutable,"playlists":lib["playlists"].as_array().unwrap().iter().map(|l|json!([l["id"],l["name"],l["trackCount"]])).collect::<Vec<_>>(),"liked":rows(&likes),"private":rows(&main)}))
 }).await??)
}
async fn ready(
    h: H,
    cx: &mut AsyncApp,
    label: &str,
    condition: impl Fn(&Value) -> bool,
) -> Result<Value> {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        frame(h, cx).await?;
        let st = h.update(cx, |v, _, cx| v.provider_library.read(cx).observed())?;
        if condition(&st) {
            return Ok(st);
        }
        ensure!(
            Instant::now() < until,
            "{label}: detail {}, count {}, busy {}, error {}",
            st["detail"],
            st["count"],
            st["busy"],
            st["error"]
        );
    }
}
fn picture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> Result<()> {
    cx.update_window(h.into(), |_, w, _| {
        hidden(w)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
pub(super) async fn flow(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
) -> Result<()> {
    let before = dataset(rt, cx).await?;
    ensure!(
        before["sourceCanLike"] == false
            && before["liked"].as_array().unwrap().len() == 2
            && before["private"].as_array().unwrap().len() == 3
    );
    ensure!(
        before["private"][0][1] == "堤岸的灯"
            && before["private"][0][1] == before["private"][1][1]
            && before["private"][2][1] == "旧港潮声"
            && before["private"][0][0] == "qq:QQBEACONA"
            && before["private"][1][0] == "qq:QQBEACONB"
    );
    h.update(cx, |v, _, cx| v.navigate_to_page("library", cx))?;
    ready(h, cx, "QQ library", |s| {
        s["provider"] == "qq" && s["busy"] == false
    })
    .await?;
    has(h, cx, "stream-card-7001").await?;
    picture(h, out, "01-library", cx)?;
    click(h, "stream-liked-open", cx)?;
    ready(h, cx, "open liked without playing", |s| {
        s["count"] == 2 && s["busy"] == false
    })
    .await?;
    ensure!(
        rt.app()
            .playback()
            .snapshot()
            .window
            .as_ref()
            .is_none_or(|w| w.queue.total == 0),
        "ordinary card click started playing"
    );
    h.update(cx, |v, _, cx| {
        v.provider_library.update(cx, |lib, cx| lib.back(cx))
    })?;
    has(h, cx, "stream-liked-play").await?;
    click(h, "stream-liked-play", cx)?;
    ready(h, cx, "actual liked member list", |s| {
        s["count"] == 2 && s["busy"] == false
    })
    .await?;
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        frame(h, cx).await?;
        let snap = rt.app().playback().snapshot();
        if snap.window.as_ref().is_some_and(|w| {
            w.queue.total == 2
                && w.current
                    .as_ref()
                    .is_some_and(|e| e.track_id == "qq:QQBEACONB")
        }) {
            break;
        }
        ensure!(
            Instant::now() < until,
            "favorites-card Play All must open and play that two-track list"
        );
    }
    let liked_queue = rt.app().playback().snapshot().window.unwrap().queue.id;
    rt.app().playback().pause()?;
    picture(h, out, "02-liked", cx)?;
    h.update(cx, |v, _, cx| {
        v.provider_library.update(cx, |lib, cx| lib.back(cx))
    })?;
    has(h, cx, "stream-card-7001").await?;
    click(h, "stream-card-7001", cx)?;
    ready(h, cx, "private playlist", |s| {
        s["detail"] == "7001" && s["count"] == 3 && s["busy"] == false
    })
    .await?;
    picture(h, out, "03-private-members", cx)?;
    click(h, "stream-row-play-1", cx)?;
    let until = Instant::now() + Duration::from_secs(15);
    let (total, bytes) = loop {
        frame(h, cx).await?;
        let p = rt.app().playback().snapshot();
        if let Some(w) = p.window.as_ref()
            && w.current
                .as_ref()
                .is_some_and(|e| e.track_id == "qq:QQBEACONB")
        {
            let total = w.queue.total as usize;
            let b = rt
                .app()
                .playback()
                .native()
                .unwrap()
                .engine
                .pull_bridge_audio(2048)?;
            if b.info.pcm.playing != 0
                && b.bytes
                    .chunks_exact(4)
                    .any(|x| f32::from_le_bytes(x.try_into().unwrap()).abs() > 0.001)
            {
                break (total, b.bytes.len());
            }
        }
        ensure!(
            Instant::now() < until,
            "target row did not start original QQ recording"
        );
    };
    ensure!(total == 3 && bytes > 0);
    picture(h, out, "04-playing-selected", cx)?;
    rt.app().playback().pause()?;
    let private_queue = rt.app().playback().snapshot().window.unwrap().queue.id;
    let after = dataset(rt, cx).await?;
    ensure!(
        before == after,
        "reading/playing the list changed the server shelf"
    );
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"source":before,"cardOpenOnly":true,"privateQueueId":private_queue,"likedQueueId":liked_queue,"favoriteCardPlayAll":{"opened":"liked","queueCount":2,"first":"qq:QQBEACONB"},"unchangedAfterPlayback":true,"queueCount":total,"selected":"qq:QQBEACONB","index":1,"pcmBytes":bytes}),
        )?,
    )?;
    Ok(())
}
