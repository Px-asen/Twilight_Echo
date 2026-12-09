//! Both embedded version-manager entry points use the production controller and input dispatch.
use super::*;
use anyhow::Context as _;
use twilight_pages::version_manager::EmbeddedHost;
async fn version_ready(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..30 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            let m = &v.dialogs_host.read(cx).model.versions;
            !m.loading && !m.saving && !m.rows.is_empty()
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("version entry did not load")
}
fn snap(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    capture(h, out, name, cx)?;
    let model = h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.versions.clone()
    })?;
    fs::write(
        out.join(format!("{name}-versions.json")),
        serde_json::to_vec_pretty(&model)?,
    )?;
    Ok(())
}
async fn input_label(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    reach(h, "versions-label", cx).await?;
    cx.update_window(h.into(), |_, w, cx| {
        let mut key = gpui::Keystroke::parse("a")?;
        key.key_char = Some("Entry edition".into());
        w.dispatch_keystroke(key, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
pub(super) async fn run(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let before = db::version_store::read(rt.app().db())?;
    let _ = open_info(h, 1, cx).await?;
    let saved_rating = h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.track_info.recording.saved()
    })?;
    reach(h, "ti-tab-curation", cx).await?;
    for _ in 0..12 {
        key(h, "tab", cx)?;
        key(h, "home", cx)?;
        ready(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            v.dialogs_host.read(cx).model.track_info.recording.draft == Some(1)
        })? {
            break;
        }
    }
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .track_info
            .recording
            .draft
            == Some(1))?,
        "version-entry unsaved rating draft was not entered"
    );
    reach(h, "ti-open-versions", cx).await?;
    version_ready(h, cx).await?;
    let local = h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.versions.clone()
    })?;
    let local_track = db::library::get_track_by_id(rt.app().db(), "a1")?.unwrap();
    let local_key = rt.app().db().read(|conn| {
        db::playlist_migration::source_key(&db::music_search::track_data(conn, &local_track)?)
    })?;
    anyhow::ensure!(
        local.embedded == Some(EmbeddedHost::TrackInfo)
            && local.scope == db::version_rules::Scope::Tracks
            && local.selected.len() == 1
            && local.selected[0] == local_key
            && local
                .rows
                .iter()
                .any(|r| r.key == local.selected[0] && r.provider == "local")
    );
    snap(h, out, "versions-track-open", cx)?;
    input_label(h, cx).await?;
    reach(h, "versions-op-4", cx).await?;
    version_ready(h, cx).await?;
    snap(h, out, "versions-track-preview", cx)?;
    reach(h, "versions-cancel-preview", cx).await?;
    anyhow::ensure!(db::version_store::read(rt.app().db())?.revision == before.revision);
    reach(h, "versions-back", cx).await?;
    ready(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v.dialogs_host.read(cx).model.active_dialog
            == Some(DialogKind::TrackInfo))?
    );
    anyhow::ensure!(
        h.update(cx, |v, _, cx| {
            let m = &v.dialogs_host.read(cx).model.track_info;
            m.active_tab == 1 && m.recording.draft.is_none() && m.recording.saved() == saved_rating
        })?,
        "return must preserve tab and reread saved rating"
    );
    snap(h, out, "versions-track-return", cx)?;
    reach(h, "ti-open-versions", cx).await?;
    version_ready(h, cx).await?;
    input_label(h, cx).await?;
    reach(h, "versions-op-4", cx).await?;
    version_ready(h, cx).await?;
    reach(h, "versions-confirm", cx).await?;
    version_ready(h, cx).await?;
    let saved = db::version_store::read(rt.app().db())?;
    anyhow::ensure!(
        saved
            .graph
            .tracks
            .versions
            .iter()
            .any(|v| v.label == "Entry edition" && v.sources.contains(&local.selected[0]))
    );
    snap(h, out, "versions-track-saved", cx)?;
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .active_dialog
            .is_none()
            && v.local_pages.read(cx).model.route
                == LocalPageRoute::Playlists)?,
        "with playlist history, Escape outside an input must return to the playlist shelf"
    );
    snap(h, out, "versions-track-escape", cx)?;
    h.update(cx, |v, _, cx| {
        v.handle_local_action(
            twilight_pages::local_pages::LocalPagesAction::OpenPlaylist("source".into()),
            cx,
        )
    })?;
    ready(h, cx).await?;
    let _ = open_info(h, 0, cx).await?;
    reach(h, "ti-open-versions", cx).await?;
    version_ready(h, cx).await?;
    let online = h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.versions.clone()
    })?;
    anyhow::ensure!(
        online.selected == vec![json!(["old", "tide"]).to_string()]
            && online
                .rows
                .iter()
                .any(|r| r.key == online.selected[0] && r.provider == "old" && r.title == "Tide"),
        "online initial selection must identify the actual catalog row"
    );
    snap(h, out, "versions-online-open", cx)?;
    reach(h, "versions-back", cx).await?;
    key(h, "escape", cx)?;
    ready(h, cx).await?;
    h.update(cx, |v, _, cx| v.navigate_page_root("allSongs", false, cx))?;
    ready(h, cx).await?;
    press(h, "catalog-tools-trigger", false, cx).await?;
    press(h, "catalog-tools-音乐库整理", false, cx).await?;
    ready(h, cx).await?;
    press(h, "library-inbox-tools", false, cx).await?;
    press(h, "library-inbox-tab-versions", false, cx).await?;
    version_ready(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        let m = &v.dialogs_host.read(cx).model.versions;
        m.embedded == Some(EmbeddedHost::LibraryInbox) && m.selected.is_empty()
    })?);
    snap(h, out, "versions-inbox-open", cx)?;
    reach(h, "versions-back", cx).await?;
    ready(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        let m = &v.dialogs_host.read(cx).model;
        m.active_dialog == Some(DialogKind::LibraryInbox)
            && m.maintenance.effective_section() == "files"
    })?);
    snap(h, out, "versions-inbox-return", cx)?;
    press(h, "library-inbox-tools", false, cx).await?;
    press(h, "library-inbox-tab-versions", false, cx).await?;
    version_ready(h, cx).await?;
    snap(h, out, "versions-inbox-reopened", cx)?;
    key(h, "escape", cx)?;
    ready(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.active_dialog.is_none()
    })?);
    fs::write(
        out.join("version-entries-result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"localSelected":true,"onlineSelected":true,"cancelNoWrite":true,"ratingDraftDiscarded":true,"trackTabPreserved":true,"savedLabel":"Entry edition","trackParentReturn":true,"trackEscapeReturnsParent":false,"trackEscapeReturnsShelf":true,"inboxReturnFiles":true,"inboxEscapeCloses":true,"inboxReopened":true,"document":{"tracks":saved.graph.tracks,"albums":saved.graph.albums}}),
        )?,
    )?;
    check_source_view(h, out, rt, cx).await?;
    Ok(())
}

// Only disposable bytes are touched: one copy providing a second WAV source, and a
// deliberately invalid FLAC to verify that the legacy writer cannot report a catalog-only save.
async fn check_source_view(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let database = rt.app().db();
    let first = db::library::get_track_by_id(database, "a1")?.unwrap();
    let before = fs::read(&first.portable_path)?;
    let second = out.join("second-source.wav");
    let broken = out.join("broken-source.flac");
    fs::copy(&first.portable_path, &second)?;
    fs::write(&broken, b"not an audio container")?;
    db::library::upsert_tracks(
        database,
        &[
            db::library::TrackInput {
                id: "second-source".into(),
                title: first.title.clone(),
                artist: first.artist.clone(),
                album: first.album.clone(),
                duration: first.duration,
                source: "local".into(),
                file_path: second.canonicalize()?.to_string_lossy().into_owned(),
                ..Default::default()
            },
            db::library::TrackInput {
                id: "broken-source".into(),
                title: "Original".into(),
                source: "local".into(),
                file_path: broken.canonicalize()?.to_string_lossy().into_owned(),
                ..Default::default()
            },
        ],
    )?;
    let context = crate::library_context::TrackContext::capture(rt.app(), None, "a1", &[])?;
    anyhow::ensure!(
        context.source_count >= 2,
        "fixture must contain two real sources"
    );
    let source_count = context.source_count;
    h.update(cx, |app, _, cx| {
        app.track_context = Some(Arc::new(context));
        app.handle_local_action(
            twilight_pages::local_pages::LocalPagesAction::ContextCommand("source-picker".into()),
            cx,
        );
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |app, _, cx| {
        let m = &app.dialogs_host.read(cx).model;
        m.active_dialog == Some(DialogKind::TrackInfo)
            && m.track_info.show_sources
            && !m.track_info.editing_tags
    })?);
    capture(h, out, "local-source-choices", cx)?;
    let original_version = db::library::get_track_by_id(database, "a1")?
        .unwrap()
        .version;
    h.update(cx, |app, _, cx| {
        app.handle_dialog_action(DialogsAction::ConfirmModal(DialogKind::TrackInfo), cx)
    })?;
    anyhow::ensure!(
        db::library::get_track_by_id(database, "a1")?
            .unwrap()
            .version
            == original_version
    );
    anyhow::ensure!(
        fs::read(&first.portable_path)? == before,
        "source browsing rewrote the WAV"
    );
    let sibling = h
        .update(cx, |app, _, cx| {
            app.dialogs_host
                .read(cx)
                .model
                .track_info
                .sources
                .iter()
                .position(|s| s.track_id == "second-source")
        })?
        .context("sibling WAV missing from displayed choices")?;
    reach(h, &format!("track-source-prefer-{sibling}"), cx).await?;
    let sibling_key = crate::app_controller::versions_controller::canonical_track_source_key(
        database,
        "second-source",
    )
    .unwrap();
    let after_preference = db::version_store::read(database)?;
    anyhow::ensure!(
        after_preference
            .graph
            .tracks
            .versions
            .iter()
            .any(|v| v.preferred_source.as_ref() == Some(&sibling_key)),
        "preference was not saved for the chosen WAV"
    );
    reach(h, &format!("track-source-item-{sibling}"), cx).await?;
    anyhow::ensure!(
        h.update(cx, |app, _, cx| {
            let m = &app.dialogs_host.read(cx).model;
            m.track_editor.track_id == "second-source"
                && m.track_info.show_sources
                && !m.track_info.editing_tags
                && m.track_info
                    .sources
                    .iter()
                    .any(|s| s.track_id == "second-source" && s.is_current && s.is_preferred)
        })?,
        "switching source must display the chosen WAV and keep the picker available"
    );
    anyhow::ensure!(fs::read(&second)? == before);
    capture(h, out, "local-source-switched", cx)?;
    let sibling_revision = db::library::get_track_by_id(database, "second-source")?
        .unwrap()
        .version;
    h.update(cx, |app, _, cx| {
        let mut late = app.dialogs_host.read(cx).model.track_editor.clone();
        late.track_id = "a1".into();
        late.title = "stale original source".into();
        use twilight_pages::dialogs::track_info::CurationDialogAction as Action;
        app.handle_dialog_action(
            DialogsAction::M1Curation(Action::UpdateDraft(late.clone())),
            cx,
        );
        app.handle_dialog_action(DialogsAction::M1Curation(Action::SaveTrackTags(late)), cx);
    })?;
    anyhow::ensure!(
        fs::read(&second)? == before
            && fs::read(&first.portable_path)? == before
            && db::library::get_track_by_id(database, "second-source")?
                .unwrap()
                .version
                == sibling_revision
            && db::library::get_track_by_id(database, "a1")?
                .unwrap()
                .version
                == original_version,
        "late editor payload touched a different source"
    );
    h.update(cx, |app, _, cx| {
        app.dialogs_host.update(cx, |d, _| {
            d.model.track_info.pending_commands.push_back(
                twilight_pages::dialogs::track_info::TrackInfoCommand::PreferSource(
                    "vanished-source".into(),
                ),
            )
        });
        app.handle_dialog_action(DialogsAction::ConfirmModal(DialogKind::TrackInfo), cx);
    })?;
    anyhow::ensure!(
        db::version_store::read(database)?.revision == after_preference.revision,
        "stale source command changed a different row"
    );
    anyhow::ensure!(
        h.update(cx, |app, _, cx| !app
            .dialogs_host
            .read(cx)
            .model
            .track_info
            .error
            .is_empty())?,
        "stale source rejection must be visible"
    );
    h.update(cx, |app, _, cx| {
        app.load_track_info_dialog("broken-source", 0, cx);
        app.dialogs_host.update(cx, |d, _| {
            d.model.track_info.editing_tags = true;
            d.model.track_editor.title = "must not reach SQLite".into();
        });
        app.handle_dialog_action(DialogsAction::ConfirmModal(DialogKind::TrackInfo), cx);
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |app, _, cx| {
            let d = &app.dialogs_host.read(cx).model;
            d.active_dialog == Some(DialogKind::TrackInfo)
                && !d.track_info.saving
                && d.track_editor.title == "must not reach SQLite"
                && !d.track_info.error.is_empty()
        })?,
        "failed write must leave the editor open with a reason"
    );
    anyhow::ensure!(fs::read(&broken)? == b"not an audio container");
    anyhow::ensure!(
        db::library::get_track_by_id(database, "broken-source")?
            .unwrap()
            .title
            == "Original"
    );
    capture(h, out, "legacy-file-write-rejected", cx)?;
    fs::write(
        out.join("source-safety.json"),
        serde_json::to_vec_pretty(&json!({
            "sources":source_count,"originalRevision":original_version,"readOnlyConfirmNoWrite":true,"siblingSelectedWithoutFileWrite":true,
            "preferredSource":sibling_key,"preferenceSurvivesReload":true,"stalePreferenceNoWrite":true,"oldEditorCannotWriteSibling":true,
            "failedFileUnchanged":true,"failedCatalogUnchanged":true,"draftPreserved":true
        }))?,
    )?;
    Ok(())
}
