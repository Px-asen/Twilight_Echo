//! All Songs: real pointer/keyboard input, matching provider, disposable catalog and memory PCM.
use super::*;
use db::library::{self, TrackInput};
use gpui::{prelude::*, *};
use serde_json::Value;
use std::path::Path;
#[path="import_choices_probe.rs"] pub(super) mod import_choices;
#[path="catalog_locator_probe.rs"] pub(super) mod locator;
#[path="collection_scope_probe.rs"] pub(super) mod collection_scope;
pub(super) fn seed(
    rt: &Arc<TwilightRuntime>,
    io: &tokio::runtime::Runtime,
    profile: &Path,
) -> anyhow::Result<()> {
    single::seed(rt, io)?;
    let mut tracks = vec![];
    for i in 0..207 {
        let id = format!("library-extra-{i:03}");
        let path = profile.join("music").join(format!("{id}.wav"));
        fs::hard_link(profile.join("music/a1.wav"), &path)?;
        tracks.push(TrackInput {
            id,
            title: format!("ZZZ Extra {i:03}"),
            artist: "Mira Chen".into(),
            album: "Probe".into(),
            source: "local".into(),
            file_path: path.to_string_lossy().into_owned(),
            duration: 183.,
            ..Default::default()
        });
    }
    library::upsert_tracks(rt.app().db(), &tracks)?;
    rt.app().update_settings(|s| {
        s.track_activation_mode = twilight_core::TrackActivationMode::DoubleClick
    })?;
    let pb = rt.app().playback();
    pb.seek(9.)?;
    let s = pb.bookmarks_state()?;
    pb.add_bookmark_at_current(
        Some("manual nine"),
        s.track_id.as_deref(),
        s.occurrence_id.as_deref(),
    )?;
    let key = pb.bookmarks_state()?.items[0].track_key.clone();
    personal::upsert_bookmark(
        rt.app().db(),
        "fixture-resume",
        &key,
        "resume-24",
        24.,
        r#"{"kind":"resume","trackId":"a1"}"#,
    )?;
    let tracks = ["a1", "a2"].map(|id| db::queue::QueueInsertItem {
        track_id: id.into(),
        snapshot_json: None,
    });
    pb.load_tracks(
        &tracks,
        1,
        twilight_core::PlaybackOrderMode::ListLoop,
        "library",
        false,
    )?;
    db::playlist_shelf::create_aggregate(rt.app().db(), "已有聚合", None)?;
    Ok(())
}
async fn wait(
    h: H,
    c: &mut AsyncApp,
    label: &str,
    mut pred: impl FnMut(&TwilightDesktopApp, &App) -> bool,
) -> anyhow::Result<()> {
    for _ in 0..100 {
        c.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        if h.update(c, |a, _, cx| pred(a, cx))? {
            return Ok(());
        }
        c.background_executor()
            .timer(Duration::from_millis(38))
            .await;
    }
    anyhow::bail!(
        "timeout {label}: {:?}",
        h.update(c, |a, _, cx| {
            let p = a.local_pages.read(cx);
            (
                p.library_rows.as_ref().map(|v| v.total),
                p.model.catalog_notice.clone(),
                p.model.search_query.clone(),
                a.runtime_error.clone(),
                a.dialogs_host.read(cx).model.playlist_dialog_error.clone(),
            )
        })?
    )
}
fn keys(h: H, k: &'static str, text: Option<&str>, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let mut k = Keystroke::parse(k)?;
        if let Some(t) = text {
            k.key_char = Some(t.into())
        };
        w.dispatch_keystroke(k.clone(), cx);
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: k }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn hit(h: H, id: &str, button: MouseButton, c: &mut AsyncApp) -> anyhow::Result<()> {
    let box_ = c
        .update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|b| b.first())
                .copied()
        })
        .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
    let point = point(
        px(box_[0]
            + if id.starts_with("sl-row-") {
                8.
            } else {
                box_[2] * 0.5
            }),
        px(box_[1] + box_[3] * 0.5),
    );
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: point,
                button,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: point,
                button,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    c.background_executor()
        .timer(Duration::from_millis(60))
        .await;
    Ok(())
}
async fn context(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    hit(h, "sl-row-0", MouseButton::Right, c).await?;
    wait(h, c, "row menu", |a, cx| {
        a.local_pages.read(cx).context_menu.is_some()
    })
    .await
}
async fn action(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    use twilight_ui::ContextMenuEntry as E;
    let (parent, sub) = h
        .update(c, |a, _, cx| {
            let p = a.local_pages.read(cx);
            for (i, e) in p.context_menu.as_ref()?.1.iter().enumerate() {
                match e {
                    E::Action { id: k, .. } if k.as_ref() == id => return Some((i, None)),
                    E::Submenu { entries, .. } => {
                        if let Some(n) = entries
                            .iter()
                            .position(|v| matches!(v,E::Action{id:k,..} if k.as_ref()==id))
                        {
                            return Some((i, Some(n)));
                        }
                    }
                    _ => {}
                }
            }
            None
        })?
        .ok_or_else(|| anyhow::anyhow!("missing action {id}"))?;
    if let Some(n) = sub {
        hit(
            h,
            &format!("library-context-submenu-{parent}"),
            MouseButton::Left,
            c,
        )
        .await?;
        let child = format!("library-context-child-{parent}-item-{n}");
        wait(h, c, "submenu", |_, cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key(&child)
        })
        .await?;
        hit(h, &child, MouseButton::Left, c).await
    } else {
        hit(
            h,
            &format!("library-context-item-{parent}"),
            MouseButton::Left,
            c,
        )
        .await
    }
}
fn photo(h: H, c: &mut AsyncApp, out: &Path, id: &str) -> anyhow::Result<()> {
    h.update(c, |_, w, _| {
        w.render_to_image()?
            .save(out.join(format!("{id}.png")))
            .map_err(anyhow::Error::from)
    })??;
    Ok(())
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    c: &mut AsyncApp,
) -> anyhow::Result<()> {
    h.update(c, |a, w, cx| {
        crate::capture::present_motion_fixture(w, 1264., 727.)?;
        a.navigate_page_root("allSongs", true, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    super::super::navigation_motion_probe::resize(h, 1264., 727., c).await?;
    wait(h, c, "search input", |_, cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .contains_key("catalog-search-input")
    })
    .await?;
    if h.update(c, |a, _, cx| a.shell.read(cx).model.menu_open)? {
        hit(h, "tb-menu", MouseButton::Left, c).await?;
    }
    hit(h, "catalog-search-input", MouseButton::Left, c).await?;
    keys(h, "a", Some("Mira"), c)?;
    wait(h, c, "filtered 212 tracks", |a, cx| {
        a.local_pages
            .read(cx)
            .library_rows
            .as_ref()
            .is_some_and(|r| r.total == 212)
    })
    .await?;
    let pb = rt.app().playback();
    let db = rt.app().db();
    let old_queue = pb.snapshot().window.unwrap().queue.id;
    let agg = personal::list_playlists(db)?
        .into_iter()
        .find(|p| p.name == "已有聚合")
        .unwrap()
        .id;
    hit(h, "sl-row-0", MouseButton::Left, c).await?;
    keys(h, "ctrl-a", None, c)?;
    wait(h, c, "full selection", |a, cx| {
        a.local_pages.read(cx).selection.selected_count() == 212
    })
    .await?;
    context(h, c).await?;
    photo(h, c, out, "batch-menu")?;
    action(h, &format!("library:aggregate:{agg}"), c).await?;
    wait(h, c, "append", |_, _| {
        personal::get_playlist_items(db, &agg).is_ok_and(|v| v.len() == 212)
    })
    .await?;
    context(h, c).await?;
    action(h, "library:aggregate-create", c).await?;
    wait(h, c, "name dialog", |a, cx| {
        a.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::PlaylistAction)
    })
    .await?;
    keys(h, "a", Some("曲库精选"), c)?;
    wait(h, c, "name", |a, cx| {
        a.dialogs_host.read(cx).model.playlist_name_input == "曲库精选"
    })
    .await?;
    photo(h, c, out, "create-aggregate")?;
    hit(h, "dlg-confirm", MouseButton::Left, c).await?;
    wait(h, c, "created", |a, cx| {
        a.dialogs_host.read(cx).model.active_dialog.is_none()
            && a.local_pages.read(cx).selection.selected_count() == 0
    })
    .await?;
    let created = personal::list_playlists(db)?
        .into_iter()
        .find(|p| p.name == "曲库精选" && p.kind == "aggregate")
        .unwrap();
    let rows = personal::get_playlist_items(db, &created.id)?;
    let ids = rows.iter().map(|r| r.track_id.clone()).collect::<Vec<_>>();
    anyhow::ensure!(
        ids.len() == 212
            && rows
                .iter()
                .all(|r| r.source == "local" && r.snapshot_json.is_some())
            && ids
                == personal::get_playlist_items(db, &agg)?
                    .into_iter()
                    .map(|r| r.track_id)
                    .collect::<Vec<_>>()
    );
    context(h, c).await?;
    photo(h, c, out, "single-menu")?;
    action(h, "library:rematch", c).await?;
    let data = || -> anyhow::Result<Value> {
        let t = library::get_track_by_id(db, "a1")?.unwrap();
        Ok(library::metadata_match::read(db, "a1", t.version)?)
    };
    wait(h, c, "match", |_, _| {
        data().is_ok_and(|v| v["metadataMatch"]["trackId"] == "fixture:daybreak")
    })
    .await?;
    context(h, c).await?;
    action(h, "library:clear-match", c).await?;
    wait(h, c, "clear", |_, _| {
        data().is_ok_and(|v| v["metadataMatch"].is_null())
    })
    .await?;
    let cleared = data()?;
    anyhow::ensure!(
        cleared["lyrics"] == "[00:00] Embedded line"
            && pb.snapshot().window.unwrap().queue.id == old_queue
    );
    context(h, c).await?;
    action(h, "library:bookmark", c).await?;
    wait(h, c, "bookmark play", |_, _| {
        pb.snapshot().window.as_ref().is_some_and(|w| {
            w.queue.total == 212 && w.current.as_ref().is_some_and(|v| v.track_id == "a1")
        })
    })
    .await?;
    let state = pb.snapshot();
    let win = state.window.unwrap();
    let pos = state.clock.position;
    let mode = state.play_mode;
    let mut queue_ids = vec![];
    for off in [0, 200] {
        queue_ids.extend(
            db::queue::read_queue_page(db, &win.queue.id, off, 200)?
                .items
                .into_iter()
                .map(|r| r.track_id),
        );
    }
    anyhow::ensure!(
        pos >= 23.9
            && pos < 27.
            && mode == twilight_core::PlaybackOrderMode::ListLoop
            && queue_ids == ids,
        "incorrect bookmark position/mode/order: {pos} {mode:?}"
    );
    pb.pause()?;
    photo(h, c, out, "bookmark-playing")?;
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"append":agg,"created":created.id,"ids":ids,"metadataCleared":cleared["metadataMatch"].is_null(),"lyrics":cleared["lyrics"],"bookmarkPosition":pos,"mode":format!("{mode:?}"),"originalQueueUntouchedUntilPlay":true}),
        )?,
    )?;
    Ok(())
}
