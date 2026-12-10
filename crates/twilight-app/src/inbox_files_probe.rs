//! A whole file-workbench batch runs against disposable WAVs and production input/controller paths.
use super::*;
use db::library::{self, PhysicalFileInput, TrackInput};
pub(super) fn seed(rt: &TwilightRuntime) -> anyhow::Result<()> {
    let root = rt.app().paths().data_dir.join("inbox-music");
    fs::create_dir_all(&root)?;
    let original = wav();
    let mut rows = vec![];
    let mut files = vec![];
    for i in 0..65 {
        let path = root.join(format!("review-{i:03}.wav"));
        fs::write(&path, &original)?;
        let raw = path.to_string_lossy().into_owned();
        let payload = json!({"id":format!("review-{i}"),"source":"local","title":format!("Review song {:03}",i+1),"artist":"Nils Mori","album":"File review collection","filePath":raw,"fileName":format!("review-{i:03}.wav"),"duration":1,"size":original.len(),"format":"wav","sampleRate":8000,"bitDepth":16,"cover":null,"lyrics":null,"addedAt":1764057600000i64+i});
        let mut payload = payload;
        if i == 0 {
            payload["metadataMatch"] = json!({"providerId":"fixture","trackId":"remote-review","confidence":"medium","score":0.7});
        }
        files.push(PhysicalFileInput {
            abs_path: raw.clone(),
            size: original.len() as i64,
            mtime_ms: fs::metadata(&path)?
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis() as i64,
            ..Default::default()
        });
        rows.push(TrackInput {
            id: format!("review-{i}"),
            file_key: db::identity::compute_stable_hex_id(
                "file:",
                &db::identity::normalize_portable_library_path(&raw),
            ),
            source: "local".into(),
            title: format!("Review song {:03}", i + 1),
            artist: "Nils Mori".into(),
            album: "File review collection".into(),
            file_path: raw,
            duration: 1.,
            sample_rate: Some(8000),
            bits_per_sample: Some(16),
            codec: "wav".into(),
            added_at: 1764057600000 + i,
            source_payload_json: Some(payload.to_string()),
            ..Default::default()
        });
    }
    library::upsert_physical_files(rt.app().db(), &files)?;
    library::upsert_tracks(rt.app().db(), &rows)?;
    rt.app().update_settings(|s| {
        s.watch_library = false;
        s.library_folders.push(root.to_string_lossy().into_owned());
    })?;
    Ok(())
}
fn wav() -> Vec<u8> {
    let mut b = vec![];
    b.extend(b"RIFF");
    b.extend(16036_u32.to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16_u32.to_le_bytes());
    b.extend(1_u16.to_le_bytes());
    b.extend(1_u16.to_le_bytes());
    b.extend(8000_u32.to_le_bytes());
    b.extend(16000_u32.to_le_bytes());
    b.extend(2_u16.to_le_bytes());
    b.extend(16_u16.to_le_bytes());
    b.extend(b"data");
    b.extend(16000_u32.to_le_bytes());
    b.resize(16044, 0);
    b
}
async fn settled(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..90 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            let m = &v.dialogs_host.read(cx).model;
            !m.maintenance.files.loading
                && !m.maintenance.files.marking
                && !m.file_tags.as_ref().is_some_and(|m| m.busy)
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("file workbench did not settle")
}
async fn reach(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..25 {
        frame(h, cx).await?;
        let b = cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|r| r.first())
                .copied()
        });
        let height = cx.update_window(h.into(), |_, w, _| w.viewport_size().height.as_f32())?;
        if b.is_some_and(|b| (3.0..height - 3.0).contains(&(b[1] + b[3] / 2.))) {
            press(h, id, false, cx).await?;
            return settled(h, cx).await;
        }
        scroll(
            h,
            if b.is_some_and(|b| b[1] < 8.) {
                240.
            } else {
                -240.
            },
            cx,
        )
        .await?;
    }
    anyhow::bail!("file workbench control unreachable: {id}")
}
fn snap(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    shot(h, out, name, cx)?;
    h.update(cx,|v,_,cx|fs::write(out.join(format!("{name}-files.json")),serde_json::to_vec_pretty(&json!({"files":v.dialogs_host.read(cx).model.maintenance.files,"tags":v.dialogs_host.read(cx).model.file_tags})).unwrap()))??;
    Ok(())
}
async fn choose(h: H, field: &str, index: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    reach(h, &format!("inbox-files-{field}-trigger"), cx).await?;
    reach(h, &format!("inbox-files-{field}-opt-{index}"), cx).await
}
async fn title(h: H, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    reach(h, "file-tags-title", cx).await?;
    key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        let mut key = gpui::Keystroke::parse("a")?;
        key.key_char = Some(value.into());
        w.dispatch_keystroke(key, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let result = body(h, out, rt, cx).await;
    if result.is_err() {
        let _ = snap(h, out, "files-failure", cx);
    }
    fs::write(
        out.join("inbox-files-run.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":result.is_ok(),"error":result.as_ref().err().map(|e|format!("{e:#}"))}),
        )?,
    )?;
    h.update(cx, |_, w, _| w.remove_window())?;
    result
}
async fn body(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let file = rt.app().paths().data_dir.join("inbox-music/review-000.wav");
    let original = fs::read(&file)?;
    let count = || {
        rt.app()
            .db()
            .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get::<_, i64>(0))?))
    };
    let initial_count = count()?;
    h.update(cx, |v, _, cx| v.navigate_page_root("allSongs", false, cx))?;
    ready(h, cx).await?;
    reach(h, "catalog-tools-trigger", cx).await?;
    reach(h, "catalog-tools-音乐库整理", cx).await?;
    reach(h, "library-inbox-tab-files", cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .maintenance
            .files
            .rows
            .len())?
            == 1
    );
    snap(h, out, "files-default", cx)?;
    let first = h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.maintenance.files.rows[0].index
    })?;
    reach(h, &format!("inbox-files-row-{first}"), cx).await?;
    snap(h, out, "files-inspected", cx)?;
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        v.dialogs_host
            .read(cx)
            .model
            .maintenance
            .files
            .selected
            .is_empty()
    })?);
    reach(h, "inbox-files-optional", cx).await?;
    choose(h, "kind", 1, cx).await?;
    reach(h, "inbox-files-select-page", cx).await?;
    snap(h, out, "files-selected-page1", cx)?;
    reach(h, "inbox-files-next", cx).await?;
    let second = h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.maintenance.files.rows[0].index
    })?;
    reach(h, &format!("inbox-files-check-{second}"), cx).await?;
    snap(h, out, "files-cross-page", cx)?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .maintenance
            .files
            .selected
            .len())?
            == 51
    );
    reach(h, "inbox-files-prev", cx).await?;
    let rev = library::get_browse_revision(rt.app().db(), "library")?;
    reach(h, "inbox-files-done", cx).await?;
    anyhow::ensure!(library::get_browse_revision(rt.app().db(), "library")? == rev);
    choose(h, "status", 2, cx).await?;
    snap(h, out, "files-marked-done", cx)?;
    reach(h, "inbox-files-select-page", cx).await?;
    reach(h, "inbox-files-ignore", cx).await?;
    choose(h, "status", 1, cx).await?;
    snap(h, out, "files-marked-ignored", cx)?;
    choose(h, "kind", 3, cx).await?;
    choose(h, "status", 0, cx).await?;
    let first = h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.maintenance.files.rows[0].index
    })?;
    reach(h, &format!("inbox-files-check-{first}"), cx).await?;
    reach(h, "inbox-files-edit", cx).await?;
    snap(h, out, "tags-open", cx)?;
    title(h, "Reviewed title", cx).await?;
    reach(h, "file-tags-preview", cx).await?;
    snap(h, out, "tags-preview", cx)?;
    anyhow::ensure!(fs::read(&file)? == original);
    reach(h, "file-tags-close", cx).await?;
    snap(h, out, "tags-cancel-return", cx)?;
    anyhow::ensure!(fs::read(&file)? == original);
    reach(h, "inbox-files-edit", cx).await?;
    title(h, "Reviewed title", cx).await?;
    reach(h, "file-tags-preview", cx).await?;
    reach(h, "file-tags-write", cx).await?;
    reach(h, "file-tags-results", cx).await?;
    snap(h, out, "tags-written", cx)?;
    anyhow::ensure!(
        count()? == initial_count,
        "tag rescan duplicated library rows"
    );
    anyhow::ensure!(
        twilight_core::twilight_media::tags::read_audio_metadata(&file, false)?.title
            == "Reviewed title"
    );
    reach(h, "file-tags-restore", cx).await?;
    snap(h, out, "tags-restored", cx)?;
    anyhow::ensure!(
        count()? == initial_count,
        "restore rescan duplicated library rows"
    );
    anyhow::ensure!(fs::read(&file)? == original);
    reach(h, "file-tags-tab-duplicates", cx).await?;
    snap(h, out, "tags-duplicates", cx)?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| {
            let m = v.dialogs_host.read(cx).model.file_tags.as_ref().unwrap();
            m.duplicates
                .as_ref()
                .and_then(|r| r.groups.first())
                .and_then(|g| g.items.first())
                .is_some_and(|r| r.id == "review-0")
        })?,
        "a rescanned filename sorted behind all its unchanged siblings"
    );
    reach(h, "file-tags-close", cx).await?;
    // Reindex can legitimately remove the old medium match; open a fresh physical-file selection.
    choose(h, "kind", 1, cx).await?;
    choose(h, "status", 0, cx).await?;
    let index = h
        .update(cx, |v, _, cx| {
            v.dialogs_host
                .read(cx)
                .model
                .maintenance
                .files
                .rows
                .iter()
                .find(|r| r.id == "review-0")
                .map(|r| r.index)
        })?
        .ok_or_else(|| anyhow::anyhow!("restored physical file missing"))?;
    reach(h, &format!("inbox-files-check-{index}"), cx).await?;
    reach(h, "inbox-files-edit", cx).await?;
    fs::write(&file, b"invalid wave")?;
    title(h, "Retry title", cx).await?;
    reach(h, "file-tags-preview", cx).await?;
    reach(h, "file-tags-write", cx).await?;
    reach(h, "file-tags-results", cx).await?;
    snap(h, out, "tags-failed", cx)?;
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        v.dialogs_host
            .read(cx)
            .model
            .file_tags
            .as_ref()
            .unwrap()
            .receipt
            .rows
            .iter()
            .all(|r| r.status != "success")
    })?);
    fs::write(&file, &original)?;
    reach(h, "file-tags-retry", cx).await?;
    snap(h, out, "tags-retry-preview", cx)?;
    reach(h, "file-tags-write", cx).await?;
    snap(h, out, "tags-retry-written", cx)?;
    anyhow::ensure!(
        twilight_core::twilight_media::tags::read_audio_metadata(&file, false)?.title
            == "Retry title"
    );
    reach(h, "file-tags-restore", cx).await?;
    anyhow::ensure!(fs::read(&file)? == original);
    reach(h, "file-tags-close", cx).await?;
    reach(h, "inbox-files-detect", cx).await?;
    snap(h, out, "files-duplicates", cx)?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .maintenance
            .files
            .total)?
            > 1
    );
    let old_job = rt.app().scan_service().snapshot().job_id;
    reach(h, "inbox-files-rescan", cx).await?;
    for _ in 0..120 {
        frame(h, cx).await?;
        let snapshot = rt.app().scan_service().snapshot();
        if snapshot.job_id != old_job
            && !snapshot.state.is_active()
            && h.update(cx, |v, _, cx| {
                let files = &v.dialogs_host.read(cx).model.maintenance.files;
                !files.rescanning && !files.loading && files.counts.duplicate == 0
            })?
        {
            break;
        }
    }
    let scan = rt.app().scan_service().snapshot();
    anyhow::ensure!(
        old_job != scan.job_id
            && scan.state == twilight_core::scan_service::ScanJobState::Completed,
        "full file-workbench rescan: {scan:?}"
    );
    anyhow::ensure!(
        count()? == initial_count,
        "full rescan duplicated library rows"
    );
    anyhow::ensure!(
        h.update(cx, |v, _, cx| {
            let files = &v.dialogs_host.read(cx).model.maintenance.files;
            !files.loading
                && !files.rescanning
                && files.counts.duplicate == 0
                && files.error.is_empty()
        })?,
        "stale duplicate review remained after rescan"
    );
    fs::write(
        out.join("files-full-rescan.json"),
        serde_json::to_vec_pretty(&scan)?,
    )?;
    snap(h, out, "files-rescanned", cx)?;
    reach(h, "library-inbox-close", cx).await?;
    reach(h, "sl-row-0-title", cx).await?;
    reach(h, "ti-edit-tags", cx).await?;
    let selected_id = h.update(cx, |v, _, cx| {
        let host = v.dialogs_host.read(cx);
        let editor = host
            .model
            .file_tags
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("track editor did not open"))?;
        anyhow::ensure!(editor.embedded_track && editor.selection_ready && editor.files.len() == 1);
        anyhow::ensure!(editor.files[0].id == host.model.track_info.recording.selection.track);
        Ok::<_, anyhow::Error>(editor.files[0].id.clone())
    })??;
    snap(h, out, "tags-track-open", cx)?;
    key(h, "escape", cx)?;
    settled(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| {
            let host = v.dialogs_host.read(cx);
            host.model.file_tags.is_none()
                && host.model.active_dialog == Some(DialogKind::TrackInfo)
                && host.model.track_info.recording.selection.track == selected_id
        })?,
        "Escape from the editor must return to the same song information"
    );
    snap(h, out, "tags-track-return", cx)?;
    fs::write(
        out.join("inbox-files-result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"statusOnly":true,"crossPageSelection":true,"previewNoWrite":true,"cancelNoWrite":true,"realFileWritten":true,"realFileRestored":true,"failedRetry":true,"explicitDuplicates":true}),
        )?,
    )?;
    Ok(())
}
