//! Acceptance for real 0.1.18 favorite folders; a multipart recording is not a playlist position.
use super::*;
use serde_json::{Value, json};
use std::path::Path;
const PID: &str = "com.twilightecho.provider.bilibili";
const BV: &str = "BV1Qx411c7A1";
type H = WindowHandle<TwilightDesktopApp>;
async fn rpc(
    rt: &Arc<TwilightRuntime>,
    method: &'static str,
    args: Vec<Value>,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    let r = rt.clone();
    Ok(gpui_tokio::Tokio::spawn(cx, async move {
        r.plugin_manager()
            .invoke_provider(PID, "bili", method, &args, None)
            .await
    })
    .await??)
}
async fn visible(h: H, k: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let t = Instant::now() + Duration::from_secs(16);
    loop {
        frame(h, cx).await?;
        if h.update(cx, |_, _, c| {
            c.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key(k)
        })? {
            return Ok(());
        }
        anyhow::ensure!(Instant::now() < t, "{k} missing");
    }
}
async fn reads(rt: &Arc<TwilightRuntime>, off: usize, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    rpc(
        rt,
        "fetchPlaylistTracksPage",
        vec![json!("41001"), json!(off), json!(2), json!(true)],
        cx,
    )
    .await
}
fn ids(p: &Value) -> Vec<&str> {
    p["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["id"].as_str())
        .collect()
}
async fn menu(h: H, row: usize, cmd: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let before = h.update(cx, |v, _, c| {
        v.provider_library.read(c).observed()["actions"]["receipt"]
            .as_u64()
            .unwrap_or(0)
    })?;
    let row_id = format!("stream-row-{row}");
    visible(h, &row_id, cx).await?;
    cx.update_window(h.into(), |_, w, c| {
        hidden(w)?;
        let b = c.global::<twilight_ui::audit::NativeUiAudit>().elements[&row_id][0];
        let pos = gpui::point(px(b[0] + 0.38 * b[2]), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: pos,
                ..Default::default()
            }),
            c,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position: pos,
                button: gpui::MouseButton::Right,
                click_count: 1,
                ..Default::default()
            }),
            c,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                position: pos,
                button: gpui::MouseButton::Right,
                click_count: 1,
                ..Default::default()
            }),
            c,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    let key = format!("stream-menu-{row}-item-{cmd}");
    visible(h, &key, cx).await?;
    click(h, &key, cx)?;
    let until = Instant::now() + Duration::from_secs(14);
    loop {
        frame(h, cx).await?;
        let v = h.update(cx, |a, _, c| {
            a.provider_library.read(c).observed()["actions"].clone()
        })?;
        if v["receipt"].as_u64().unwrap_or(0) > before {
            anyhow::ensure!(v["notice"][1] != true, "provider menu rejected: {v}");
            break;
        }
        anyhow::ensure!(Instant::now() < until, "no completion of {cmd}: {v}");
    }
    Ok(())
}
async fn reload(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |a, _, c| a.navigate_to_page("search", c))?;
    frame(h, cx).await?;
    h.update(cx, |a, _, c| a.navigate_to_page("library", c))?;
    visible(h, "stream-card-41001", cx).await?;
    click(h, "stream-card-41001", cx)?;
    frame(h, cx).await?;
    Ok(())
}
async fn filter(h: H, text: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    visible(h, "stream-detail-query", cx).await?;
    click(h, "stream-detail-query", cx)?;
    super::super::lyrics_settings_probe::key(h, "ctrl-a", cx)?;
    if text.is_empty() {
        super::super::lyrics_settings_probe::key(h, "backspace", cx)?;
    } else {
        cx.update_window(h.into(), |_, w, c| {
            hidden(w)?;
            let mut k = gpui::Keystroke::parse("x")?;
            k.key_char = Some(text.to_string());
            w.dispatch_keystroke(k, c);
            Ok::<_, anyhow::Error>(())
        })??;
    }
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        frame(h, cx).await?;
        let s = h.update(cx, |v, _, c| v.provider_library.read(c).observed())?;
        if s["query"] == text && s["filtered"] == if text.is_empty() { 3 } else { 1 } {
            break;
        }
        anyhow::ensure!(Instant::now() < until, "query failed: {s}");
    }
    Ok(())
}
pub(super) async fn exercise(
    h: H,
    cx: &mut AsyncApp,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
) -> anyhow::Result<()> {
    let hwnd = h.update(cx, |_, w, _| {
        crate::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { super::super::settings_navigation_probe::size_hidden(hwnd, 1120, 900) })
        .await?;
    frame(h, cx).await?;
    let cache = rt.plugin_manager().settings_repository();
    cache.set(PID,"auth",json!({"cookie":"fixture=offline; buvid3=offline; bili_jct=favorite-qa; SESSDATA=offline-bili-qr"}),false)?;
    let login = rpc(rt, "checkLogin", vec![], cx).await?;
    anyhow::ensure!(
        login["loggedIn"] == true,
        "collection fixture not signed in"
    );
    let folders = rpc(rt, "fetchUserLibrary", vec![], cx).await?;
    anyhow::ensure!(
        folders["playlists"]
            .as_array()
            .is_some_and(|a| a.iter().any(|p| p["id"] == "41001" && p["trackCount"] == 4)),
        "folder count/identity wrong: {folders}"
    );
    let first = reads(rt, 0, cx).await?;
    let second = reads(rt, 2, cx).await?;
    let p1 = format!("bili:{BV}:8401");
    let p2 = format!("bili:{BV}:8402");
    let extra = "bili:BV1Rx411c7A2:8501";
    anyhow::ensure!(
        ids(&first) == [p1.as_str(), p2.as_str()]
            && ids(&second) == [extra]
            && first["hasMore"] == true
            && first["nextOffset"] == 2
            && first["total"].is_null(),
        "wrong original paginated member map: {first}, {second}"
    );
    h.update(cx, |a, _, c| a.navigate_to_page("library", c))?;
    visible(h, "stream-card-41001", cx).await?;
    snap(h, cx, out, "collection-shelf")?;
    click(h, "stream-card-41001", cx)?;
    let group = format!("stream-part-group-bili:{BV}");
    visible(h, &group, cx).await?;
    anyhow::ensure!(
        !h.update(cx, |_, _, c| c
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .contains_key("stream-row-play-1"))?,
        "P2 was active before expansion"
    );
    snap(h, cx, out, "collection-folded")?;
    click(h, &group, cx)?;
    visible(h, "stream-row-play-1", cx).await?;
    snap(h, cx, out, "collection-parts")?;

    if std::env::var_os("TWILIGHT_GPUI_BILI_INLINE").is_some() {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            frame(h, cx).await?;
            if h.update(cx, |a, _, c| {
                let l = a.provider_library.read(c);
                (l.observed_heart(0), l.observed_heart(1))
            })? == (Some(true), Some(true))
            {
                break;
            }
            anyhow::ensure!(
                Instant::now() < deadline,
                "sibling hearts did not resolve from the original provider"
            );
        }
        let current = || {
            rt.app()
                .playback()
                .snapshot()
                .window
                .and_then(|w| w.current.map(|v| v.entry_id))
        };
        let initial = current();
        snap(h, cx, out, "inline-collected")?;
        click(h, "stream-row-like-1", cx)?;
        let deadline = Instant::now() + Duration::from_secs(18);
        let after = loop {
            frame(h, cx).await?;
            let state = h.update(cx, |a, _, c| a.provider_library.read(c).observed())?;
            if state["filtered"] == 1 && state["busy"] == false {
                break state;
            }
            anyhow::ensure!(
                Instant::now() < deadline,
                "inline click did not reopen the changed folder: {state}"
            );
        };
        anyhow::ensure!(
            initial == current() && after["selected"].is_null() && after["selectedCount"] == 0,
            "heart click activated its parent row"
        );
        let p1_liked = rpc(rt, "isTrackLiked", vec![json!(p1)], cx).await?;
        let p2_liked = rpc(rt, "isTrackLiked", vec![json!(p2)], cx).await?;
        let mut members = vec![];
        for off in [0, 2] {
            members.extend(
                ids(&reads(rt, off, cx).await?)
                    .into_iter()
                    .map(str::to_owned),
            );
        }
        anyhow::ensure!(
            p1_liked == false && p2_liked == false && members == [extra],
            "unlike did not clear the whole video"
        );
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            frame(h, cx).await?;
            if h.update(cx, |a, _, c| {
                a.provider_library.read(c).observed_heart(0).is_some()
            })? {
                break;
            }
            anyhow::ensure!(Instant::now() < until, "remaining row unresolved");
        }
        snap(h, cx, out, "inline-removed")?;
        h.update(cx, |a, _, c| a.provider_library.update(c, |l, c| l.back(c)))?;
        visible(h, "stream-card-41001", cx).await?;
        let folder_count = h.update(cx, |a, _, c| {
            a.provider_library.read(c).observed_folder_count("41001")
        })?;
        anyhow::ensure!(
            folder_count == Some(3),
            "library shelf kept the old upstream resource count: {folder_count:?}"
        );
        fs::write(
            out.join("inline-receipt.json"),
            serde_json::to_vec_pretty(
                &json!({"source":"bili","version":"0.1.18","clicked":"P2 heart","before":[true,true],"after":[p1_liked,p2_liked],"sourceFolderAfter":members,"nativeRemainingRows":after["filtered"],"shelfRawResourceCount":folder_count,"currentEntryUnchanged":true,"rowSelectionUnchanged":true}),
            )?,
        )?;
        return Ok(());
    }
    rt.app().playback().set_volume(0.75)?;
    click(h, "stream-row-play-1", cx)?;
    let end = Instant::now() + Duration::from_secs(20);
    let mut buf = vec![];
    let native = rt
        .app()
        .playback()
        .native()
        .ok_or_else(|| anyhow::anyhow!("missing Bridge"))?;
    let measurement = 'pcm: loop {
        frame(h, cx).await?;
        let w = rt.app().playback().snapshot().window;
        if let Some(w) = w
            && let Some(c) = w.current.as_ref()
            && c.track_id == p2
        {
            for _ in 0..8 {
                let Some(p) = native.engine.pull_bridge_pcm_timeline(2048, 2, 16384)? else {
                    break;
                };
                let rate = p.pcm_info.sample_rate as f32;
                let channels = p.pcm_info.channels.max(1) as usize;
                for f in p.pcm_samples.chunks(channels) {
                    buf.push(f[0]);
                }
                if buf.len() >= 8192 {
                    let hz = buf.windows(2).filter(|s| s[0] <= 0. && s[1] > 0.).count() as f32
                        * rate
                        / buf.len() as f32;
                    let peak = buf.iter().copied().fold(0_f32, |a, x| a.max(x.abs()));
                    if peak > 0.005 && (hz - 784.).abs() < 16. {
                        let rows = twilight_core::twilight_db::queue::read_queue_page(
                            rt.app().db(),
                            &w.queue.id,
                            0,
                            10,
                        )?;
                        let seq = rows
                            .items
                            .iter()
                            .map(|e| e.track_id.clone())
                            .collect::<Vec<_>>();
                        anyhow::ensure!(
                            seq == [p1.clone(), p2.clone(), extra.into()] && w.queue.index == 1,
                            "queue did not preserve original part ordering"
                        );
                        break 'pcm json!({"id":c.track_id,"entry":c.entry_id,"frequency":hz,"expectedHz":784,"frames":buf.len(),"sampleRate":rate,"channels":channels,"peak":peak,"queue":seq,"backend":native.engine.playback_info()?.output_info.actual_backend});
                    }
                    buf.clear();
                }
            }
        }
        anyhow::ensure!(
            Instant::now() < end,
            "no selected P2 PCM; {:?}",
            rt.app().playback().snapshot().clock
        );
    };
    snap(h, cx, out, "collection-p2-playing")?;
    rt.app().playback().pause()?;
    filter(h, "夜航返场", cx).await?;
    visible(h, &group, cx).await?;
    let visible_part = h.update(cx, |_, _, c| {
        c.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .contains_key("stream-row-play-0")
    })?;
    anyhow::ensure!(visible_part, "filtered match hidden under folded group");
    snap(h, cx, out, "collection-filter")?;
    filter(h, "", cx).await?;
    visible(h, &group, cx).await?;
    anyhow::ensure!(
        !h.update(cx, |_, _, c| c
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .contains_key("stream-row-play-1"))?,
        "clearing query retained automatic P2 expansion"
    );
    snap(h, cx, out, "collection-cleared")?;
    click(h, &group, cx)?;
    visible(h, "stream-row-play-1", cx).await?;
    let same = rpc(rt, "isTrackLiked", vec![json!(&p2)], cx).await?;
    anyhow::ensure!(same == true);
    menu(h, 1, "provider-unlike", cx).await?;
    let removed = reads(rt, 0, cx).await?;
    let other = reads(rt, 2, cx).await?;
    let after_clear = [ids(&removed), ids(&other)].concat();
    anyhow::ensure!(
        after_clear == [extra] && rpc(rt, "isTrackLiked", vec![json!(&p1)], cx).await? == false,
        "removing a part failed to remove both occurrences (video-scoped)"
    );
    // The already displayed P1 still addresses the same video, not an unrelated result.
    snap(h, cx, out, "removed-menu-receipt")?;
    menu(h, 0, "provider-like", cx).await?;
    let restored = reads(rt, 0, cx).await?;
    anyhow::ensure!(
        ids(&restored) == [p1.as_str(), p2.as_str()]
            && rpc(rt, "isTrackLiked", vec![json!(&p2)], cx).await? == true
    );
    reload(h, cx).await?;
    visible(h, &group, cx).await?;
    anyhow::ensure!(
        !h.update(cx, |_, _, c| c
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .contains_key("stream-row-play-1"))?,
        "returning to the reloaded folder retained a stale expansion"
    );
    snap(h, cx, out, "collection-restored")?;
    fs::write(
        out.join("folder-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"installed":"0.1.18","folderId":"41001","upstreamVideoCount":4,"first":ids(&first),"nextOffset":first["nextOffset"],"second":ids(&second),"totalExpandedUnknown":first["total"].is_null(),"pcm":measurement,"afterRemoveP2":after_clear,"afterAddP1":ids(&restored),"mutationScope":"video, not individual part","sourceMenuWrites":true,"collapsedUntilClicked":true,"queryExpandsAndClearResets":true}),
        )?,
    )?;
    Ok(())
}
