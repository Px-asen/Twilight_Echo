//! Real search results, an isolated provider, SQLite favorites, and the owned Win32 confirmation.
use super::*;
use twilight_core::twilight_db::{
    browse_actions,
    library::{self, TrackInput},
    music_preferences::exclusions,
};
pub(super) async fn seed(rt: &Arc<TwilightRuntime>, dir: &Path) -> anyhow::Result<()> {
    let file = dir.join("local.wav");
    fs::write(&file, b"disposable index entry; never opened")?;
    library::upsert_tracks(
        rt.app().db(),
        &[TrackInput {
            id: "removal-local".into(),
            title: "Removal Test Local".into(),
            source: "local".into(),
            artist: "Local".into(),
            duration: 13.,
            file_path: file.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )?;
    let src = dir.join("disposable-provider");
    fs::create_dir_all(&src)?;
    fs::write(src.join("plugin.json"),json!({"id":"com.example.search-removal","name":"Offline removal fixture","version":"1.0.0","description":"Offline search actions","author":"Test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}).to_string())?;
    fs::write(
        src.join("index.js"),
        r#"module.exports={async activate(ctx){
      await ctx.twilight.mediaProviders.register({id:'removal-test',name:'Removal',capabilities:['search','like'],
        async searchSongs(q){return {items:q==='Removal Test'?['one','two'].map(s=>({id:'removal-test:'+s,source:'removal-test',title:'Removal Test '+s,artist:s,album:'Tests',duration:19})):[],total:q==='Removal Test'?2:0}},
        async likeTrack(id,v){if(id!=='one'||v!==false)throw new Error('fixture rejects '+id);return true}
      })}}"#,
    )?;
    rt.initialize_async().await?;
    let p = rt.preview_dev_dir_install(&src).await?;
    anyhow::ensure!(
        p.plugin_id == "com.example.search-removal"
            && p.permissions == ["network"]
            && !p.built_in_blocked
    );
    rt.install_dev_directory_confirmed(&src, true).await?;
    Ok(())
}
#[cfg(windows)]
async fn answer(h: H, c: &mut AsyncApp, out: &Path, yes: bool) -> anyhow::Result<()> {
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, WPARAM},
            UI::WindowsAndMessaging::*,
        },
        core::w,
    };
    anyhow::ensure!(
        std::env::var_os("TWILIGHT_GPUI_PRIVATE_DESKTOP").is_some(),
        "native dialog test requires the private desktop launcher"
    );
    let owner = h
        .update(c, |_, w, _| crate::capture::extract_window_hwnd(w))?
        .unwrap();
    for _ in 0..120 {
        let mut prev = HWND::default();
        while let Ok(dlg) = unsafe { FindWindowExW(None, Some(prev), w!("#32770"), None) } {
            prev = dlg;
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(dlg, Some(&mut pid));
            }
            if pid != std::process::id()
                || unsafe { GetWindow(dlg, GW_OWNER).ok() } != Some(owner)
                || !unsafe { IsWindowVisible(dlg) }.as_bool()
            {
                continue;
            }
            crate::capture::capture_client_to_png(
                dlg,
                &out.join(if yes { "confirm.png" } else { "cancel.png" }),
            )?;
            unsafe {
                PostMessageW(
                    Some(dlg),
                    WM_USER + 102,
                    WPARAM(if yes { 1 } else { 2 }),
                    LPARAM(0),
                )?;
            }
            return Ok(());
        }
        settle(c, 30).await;
    }
    anyhow::bail!("owned TaskDialog did not appear")
}
pub(super) async fn run(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    pointer(h, "native-search-input", true, c)?;
    key(h, "ctrl-a", c)?;
    c.update_window(h.into(), |_, w, cx| {
        let mut k = Keystroke::parse("a")?;
        k.key_char = Some("Removal Test".into());
        w.dispatch_keystroke(k, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    ready(h, c, "local + two online results", |s| {
        s["query"] == "Removal Test" && s["loading"] == false && s["total"] == 3
    })
    .await?;
    let (rt, tracks) = h.update(c, |a, _, _| {
        (
            a.runtime.clone().unwrap(),
            a.search_song_page
                .as_ref()
                .unwrap()
                .items
                .iter()
                .filter(|v| !v.local)
                .map(|v| v.track.clone())
                .collect::<Vec<_>>(),
        )
    })?;
    anyhow::ensure!(tracks.len() == 2);
    let liked =
        || twilight_core::twilight_db::music_search::favorite_states(rt.app().db(), &tracks);
    browse_actions::set_favorites(
        rt.app().db(),
        tracks.iter().cloned().map(Ok),
        true,
        &std::sync::atomic::AtomicBool::new(false),
    )?;
    let queue = rt.app().playback().snapshot().window.map(|w| w.queue);
    let local = library::get_track_by_id(rt.app().db(), "removal-local")?.unwrap();
    let path = PathBuf::from(&local.portable_path);
    for yes in [false, true] {
        if !yes {
            // Ctrl+A while a result owns keyboard focus.
            draw(h, c)?;
            let b = rect(h, "search-result-0-hit", c)?;
            c.update_window(h.into(), |_, w, cx| {
                let pos = point(px(b[0] + b[2] - 18.), px(b[1] + 12.));
                let m = Modifiers {
                    control: true,
                    ..Default::default()
                };
                for ev in [
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: pos,
                        modifiers: m,
                        ..Default::default()
                    }),
                    PlatformInput::MouseDown(MouseDownEvent {
                        position: pos,
                        button: MouseButton::Left,
                        modifiers: m,
                        click_count: 1,
                        ..Default::default()
                    }),
                    PlatformInput::MouseUp(MouseUpEvent {
                        position: pos,
                        button: MouseButton::Left,
                        modifiers: m,
                        click_count: 1,
                        ..Default::default()
                    }),
                ] {
                    w.dispatch_event(ev, cx);
                }
            })?;
            key(h, "ctrl-a", c)?;
            settle(c, 160).await;
            draw(h, c)?;
        }
        anyhow::ensure!(
            h.update(c, |a, _, _| a
                .shared
                .lock()
                .unwrap()
                .streaming
                .selected_track_ids
                .len())?
                == 3,
            "select all did not select three results"
        );
        pointer(h, "search-batch-delete", true, c)?;
        answer(h, c, out, yes).await?;
        ready(h, c, "deletion settled", |s| {
            s["loading"] == false && s["busy"] == false && (!yes || s["total"] == 2)
        })
        .await?;
        if !yes {
            anyhow::ensure!(
                library::get_track_by_id(rt.app().db(), "removal-local")?.is_some()
                    && liked()?.iter().all(|v| *v),
                "cancel mutated data"
            );
            screenshot(h, c, out, "after-cancel")?;
        }
    }
    let rows = h.update(c, |a, _, _| {
        a.shared
            .lock()
            .unwrap()
            .streaming
            .search_tracks
            .iter()
            .map(|t| t.title.clone())
            .collect::<Vec<_>>()
    })?;
    let flags = liked()?;
    let by_id = tracks
        .iter()
        .zip(flags.iter())
        .map(|(t, v)| (t["id"].as_str().unwrap().to_string(), *v))
        .collect::<std::collections::BTreeMap<_, _>>();
    anyhow::ensure!(
        rows == ["Removal Test two"]
            && by_id.get("removal-test:one") == Some(&false)
            && by_id.get("removal-test:two") == Some(&true),
        "wrong partial outcome {rows:?} {by_id:?}"
    );
    anyhow::ensure!(
        path.is_file()
            && library::get_track_by_id(rt.app().db(), "removal-local")?.is_none()
            && !exclusions::list_exclusions(rt.app().db())?.is_empty(),
        "removal did not exclude file or touched disk"
    );
    anyhow::ensure!(
        queue == rt.app().playback().snapshot().window.map(|w| w.queue),
        "queue changed"
    );
    let reported = h.update(c, |a, _, _| {
        a.notice_store.history().iter().any(|n| {
            format!("{:?}", n.kind) == "Error"
                && n.message.contains("已删除 2/3 首")
                && n.message.contains("1 首失败")
        })
    })?;
    anyhow::ensure!(
        reported,
        "missing partial-failure notice in notification center"
    );
    screenshot(h, c, out, "partial-result")?;
    fs::write(
        out.join("removal-result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"cancelPreservedAll":true,"cancelRetainedSelection":true,"localFileRetained":true,"localExcluded":true,"queueUnchanged":true,"remainingRows":rows,"appFavorites":by_id}),
        )?,
    )?;
    Ok(())
}
