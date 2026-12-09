//! Exercise a real drawer, two queue occurrences of the same WAV, and a stale rendered command.
use super::super::lyrics_settings_probe::click;
use super::*;
use twilight_shell::player_bar::{HifiToolsAction as Action, HifiToolsBridge as Bridge};

async fn reveal(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..12 {
        frame(h, cx).await?;
        let b = cx
            .update(|cx| {
                cx.global::<twilight_ui::audit::NativeUiAudit>()
                    .elements
                    .get(id)
                    .and_then(|b| b.first())
                    .copied()
            })
            .ok_or_else(|| anyhow::anyhow!("drawer control not rendered: {id}"))?;
        let x = b[0] + b[2] / 2.;
        let y = b[1] + b[3] / 2.;
        let bottom = h.update(cx, |_, w, _| w.viewport_size().height.as_f32() - 4.)?;
        if (216.0..bottom).contains(&y) {
            return Ok(());
        }
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(x), px(470.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                        px(0.),
                        px(if y >= bottom { -170. } else { 170. }),
                    )),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
    }
    anyhow::bail!("could not reveal {id}")
}
async fn press(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    reveal(h, id, cx).await?;
    click(h, id, cx)?;
    frame(h, cx).await
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let pb = rt.app().playback();
    anyhow::ensure!(
        pb.native()
            .unwrap()
            .engine
            .playback_info()?
            .output_info
            .actual_backend
            == "bridge-pcm"
    );
    if std::env::var_os("TWILIGHT_GPUI_LONG_RESUME").is_some() {
        long_resume(h, out, rt, cx).await?;
    }
    let item = queue::QueueInsertItem {
        track_id: "a1".into(),
        snapshot_json: None,
    };
    let state = pb.load_tracks(
        &[item.clone(), item],
        0,
        twilight_core::PlaybackOrderMode::Sequential,
        "library",
        false,
    )?;
    h.update(cx, |app, _, cx| app.project_playback(rt, &state, cx))?;
    frame(h, cx).await?;
    click(h, "pb-hifi", cx)?;
    frame(h, cx).await?;
    click(h, "hifi-tab-tools", cx)?;
    frame(h, cx).await?;
    let first = pb.bookmarks_state()?.occurrence_id.unwrap();
    pb.seek(20.)?;
    press(h, "hifi-ab-loop-toggle", cx).await?;
    anyhow::ensure!(pb.ab_loop_state().a.is_some_and(|a| (a - 20.).abs() < 0.1));
    pb.seek(40.)?;
    press(h, "hifi-ab-loop-toggle", cx).await?;
    anyhow::ensure!(pb.ab_loop_state().b.is_some_and(|b| (b - 40.).abs() < 0.1));
    snap(h, out, "range", cx)?;
    press(h, "hifi-ab-loop-clear", cx).await?;
    pb.seek(24.)?;
    press(h, "hifi-bookmark-add", cx).await?;
    let saved = pb.bookmarks_state()?;
    anyhow::ensure!(saved.items.len() == 1 && (saved.items[0].position_seconds - 24.).abs() < 0.1);
    snap(h, out, "bookmark", cx)?;
    let old = cx.update(|cx| cx.global::<Bridge>().on_action.clone().unwrap());
    let next = pb.next(false)?;
    h.update(cx, |app, _, cx| app.project_playback(rt, &next, cx))?;
    frame(h, cx).await?;
    let second = pb.bookmarks_state()?.occurrence_id.unwrap();
    anyhow::ensure!(first != second);
    press(h, "hifi-bookmark-jump-0", cx).await?;
    let now = pb.snapshot();
    anyhow::ensure!((now.clock.position - 24.).abs() < 0.1);
    snap(h, out, "jump-current-occurrence", cx)?;
    cx.update(|cx| old(Action::AddBookmark(Some("obsolete".into())), cx));
    frame(h, cx).await?;
    let st = pb.bookmarks_state()?;
    anyhow::ensure!(st.items.len() == 1 && st.items[0].id == saved.items[0].id);
    cx.update(|cx| old(Action::SetAbLoopA, cx));
    frame(h, cx).await?;
    anyhow::ensure!(
        pb.ab_loop_state().a.is_none()
            && pb.ab_loop_state().occurrence_id.as_deref() == Some(&*second)
    );
    snap(h, out, "old-occurrence-rejected", cx)?;
    fs::write(
        out.join("bookmark-workflow.json"),
        serde_json::to_vec_pretty(&json!({
            "backend":"bridge-pcm","first":first,"second":second,"range":[20,40],"bookmark":saved.items[0],
            "staleAddRejected":true,"staleRangeRejected":true,"jumpSeconds":now.clock.position
        }))?,
    )?;
    if std::env::var_os("TWILIGHT_GPUI_BOOKMARK_IDENTITIES").is_some() {
        identity_drawer(h, out, rt, cx).await?;
    }
    Ok(())
}
async fn identity_drawer(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let pb = rt.app().playback();
    let track = twilight_core::twilight_db::library::get_track_by_id(rt.app().db(), "a1")?.unwrap();
    let mut keys = vec![];
    for (i, (start, pos, name)) in [(0., 8., "1"), (12.25, 16., "2"), (0., 8., "return")]
        .into_iter()
        .enumerate()
    {
        let item_data = json!({"id":"a1","source":"local","title":track.title,"artist":track.artist,"album":track.album,"filePath":track.portable_path,"duration":60.,"cueRange":{"startSeconds":start,"endSeconds":start+60.},"playlistSourceSnapshot":true});
        let item = queue::QueueInsertItem {
            track_id: "a1".into(),
            snapshot_json: Some(item_data.to_string()),
        };
        let state = pb.load_tracks(
            &[item],
            0,
            twilight_core::PlaybackOrderMode::Sequential,
            "library",
            false,
        )?;
        h.update(cx, |app, _, cx| app.project_playback(rt, &state, cx))?;
        frame(h, cx).await?;
        if i < 2 {
            anyhow::ensure!(
                pb.bookmarks_state()?.items.is_empty(),
                "CUE inherited another segment"
            );
            pb.seek(pos)?;
            press(h, "hifi-bookmark-add", cx).await?;
        }
        let state = pb.bookmarks_state()?;
        anyhow::ensure!(state.items.len() == 1 && state.items[0].position_seconds == pos);
        snap(h, out, &format!("identity-cue-{name}"), cx)?;
        keys.push(state.items[0].track_key.clone());
    }
    anyhow::ensure!(keys[0] == keys[2] && keys[0] != keys[1]);
    fs::write(
        out.join("identity-workflow.json"),
        serde_json::to_vec_pretty(&json!({"keys":keys,"positions":[8,16,8],"hidden":true}))?,
    )?;
    Ok(())
}

async fn long_resume(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let pb = rt.app().playback();
    h.update(cx, |app, w, cx| {
        app.handle_shell_action(ShellAction::DismissPlaybackDrawers, w, cx)
    })?;
    anyhow::ensure!(h.update(cx, |app, _, cx| !app.shell.read(cx).model.hifi.open)?);
    let item = queue::QueueInsertItem {
        track_id: "a2".into(),
        snapshot_json: None,
    };
    pb.load_tracks(
        &[item.clone(), item.clone(), item],
        0,
        twilight_core::PlaybackOrderMode::Sequential,
        "library",
        false,
    )?;
    let first = pb.bookmarks_state()?;
    anyhow::ensure!(first.resume_offer.is_none());
    pb.play()?;
    pb.seek(185.)?;
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as i64;
    pb.tick(millis)?;
    anyhow::ensure!(
        pb.bookmarks_state()?.revision == first.revision,
        "a normal long-track progress tick wrote a bookmark"
    );
    pb.pause()?;
    let paused = pb.bookmarks_state()?;
    let point = paused
        .items
        .iter()
        .find(|b| b.kind == twilight_core::playback::BookmarkKind::Resume)
        .ok_or_else(|| anyhow::anyhow!("pause did not save the long WAV position"))?
        .position_seconds;
    anyhow::ensure!((point - 185.).abs() < 1.);
    for (id, accept) in [("resume-dismiss", false), ("resume-accept", true)] {
        let next = pb.next(false)?;
        h.update(cx, |app, _, cx| app.project_playback(rt, &next, cx))?;
        anyhow::ensure!(
            pb.bookmarks_state()?.resume_offer.is_some(),
            "fresh long-track occurrence is missing its offer"
        );
        let displayed = pb.seek(8.)?;
        h.update(cx, |app, _, cx| app.project_playback(rt, &displayed, cx))?;
        frame(h, cx).await?;
        for mode in if accept {
            &[("standard", true)][..]
        } else {
            &[("mini", false), ("compact", true)][..]
        } {
            rt.app().update_settings(|s| {
                let p = s.player_bar.get_or_insert_with(|| json!({}));
                p["mode"] = json!(mode.0);
                p["modeSource"] = json!("user");
                p["visibility"] = json!("visible");
            })?;
            h.update(cx, |app, _, cx| app.sync_shell_chrome(cx))?;
            cx.update(|cx| {
                cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| {
                    a.elements.remove("pb-resume-accept")
                })
            });
            frame(h, cx).await?;
            anyhow::ensure!(
                cx.update(|cx| cx
                    .global::<twilight_ui::audit::NativeUiAudit>()
                    .elements
                    .contains_key("pb-resume-accept"))
                    == mode.1,
                "wrong resume visibility on {} bar",
                mode.0
            );
        }
        let frame_state = snap(h, out, id, cx)?;
        let bounds = |name: &str| -> anyhow::Result<[f64; 4]> {
            Ok(serde_json::from_value(
                frame_state["controls"][name][0].clone(),
            )?)
        };
        let play = bounds("pb-play-pause")?;
        let resume = bounds("pb-resume-accept")?;
        if accept {
            anyhow::ensure!(
                resume[1] >= play[1] + play[3] - 1.,
                "standard prompt overlaps transport controls"
            );
        } else {
            anyhow::ensure!(
                resume[0] > play[0] + play[2]
                    && ((resume[1] + resume[3] / 2.) - (play[1] + play[3] / 2.)).abs() < 4.,
                "compact prompt must sit beside play on the same row: {play:?}, {resume:?}"
            );
        }
        click(
            h,
            if accept {
                "pb-resume-accept"
            } else {
                "pb-resume-dismiss"
            },
            cx,
        )?;
        frame(h, cx).await?;
        let after = pb.bookmarks_state()?;
        anyhow::ensure!(after.resume_offer.is_none());
        let pos = pb.snapshot().clock.position;
        anyhow::ensure!(
            (pos - if accept { point } else { 8. }).abs() < 1.,
            "resume action ended at {pos}"
        );
        snap(h, out, &format!("{id}-result"), cx)?;
        if !accept {
            pb.seek(0.)?;
            anyhow::ensure!(
                pb.bookmarks_state()?.resume_offer.is_none(),
                "rewinding revived a dismissed offer"
            );
        }
    }
    fs::write(
        out.join("long-resume.json"),
        serde_json::to_vec_pretty(
            &json!({"duration":1260,"savedOnPause":point,"progressTicksDoNotWrite":true,"dismissDidNotSeek":true,"rewindDidNotRearm":true,"acceptedOnThirdOccurrence":true,"acceptedAfterFiveSeconds":true,"output":"bridge-pcm"}),
        )?,
    )?;
    Ok(())
}
