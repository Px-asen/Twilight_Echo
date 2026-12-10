//! Paired shelf interactions in a hidden Windows HWND, seeded from the Electron oracle's exact descriptors.
use super::*;
use twilight_core::twilight_db::{library, personal::PlaylistItemInput};

fn records() -> anyhow::Result<Vec<serde_json::Value>> {
    Ok(serde_json::from_str(include_str!(
        "../../../scripts/fixtures/gpui-playlist-library-cards.json"
    ))?)
}
pub(super) fn seed(rt: &Arc<TwilightRuntime>) -> anyhow::Result<()> {
    let db = rt.app().db();
    for p in records()? {
        let id = p["id"].as_str().unwrap();
        let name = p["name"].as_str().unwrap();
        let kind = p["kind"].as_str().unwrap();
        let mut items = vec![];
        for (i, t) in p["trackIds"].as_array().unwrap().iter().enumerate() {
            let t = t.as_str().unwrap();
            let raw = library::get_track_by_id(db, t)?;
            let path = raw
                .as_ref()
                .map(|r| r.portable_path.clone())
                .unwrap_or_else(|| {
                    rt.app()
                        .paths()
                        .data_dir
                        .join("retired-folder/winter.wav")
                        .to_string_lossy()
                        .into_owned()
                });
            let snapshot = json!({"id":t,"source":"local","title":raw.as_ref().map(|r|r.title.as_str()).unwrap_or("旧盘录音"),"filePath":path,"artist":"Mira Chen","album":"Glass Hours","duration":183});
            items.push(PlaylistItemInput {
                entry_id: Some(format!("{id}-{i}")),
                track_id: t.into(),
                source: "local".into(),
                file_path: path,
                snapshot_json: Some(snapshot.to_string()),
                added_at: 1,
            });
        }
        personal::upsert_playlist(
            db,
            id,
            name,
            kind,
            "",
            None,
            p["isDefault"].as_bool().unwrap_or(false),
            None,
            None,
            &items,
        )?;
        let mut metadata = json!({});
        if let Some(pin) = p["pinnedAt"].as_str() {
            metadata["pinnedAt"] = pin.into();
        }
        if let Some(label) = p["sourceLabel"].as_str() {
            metadata["imported"] = json!({"version":1,"generation":"shelf-fixture","membershipRevision":1,"complete":true,"source":{"kind":"file","label":label},"importedAt":p["createdAt"],"entries":items.iter().enumerate().map(|(i,t)|json!({"position":i,"entryId":t.entry_id,"original":{"title":t.track_id},"resolution":{"state":"local","track":serde_json::from_str::<serde_json::Value>(t.snapshot_json.as_ref().unwrap()).unwrap()}})).collect::<Vec<_>>()});
        }
        let stamp = |k: &str| -> anyhow::Result<i64> {
            Ok(chrono::DateTime::parse_from_rfc3339(p[k].as_str().unwrap())?.timestamp_millis())
        };
        let (c, u) = (stamp("createdAt")?, stamp("updatedAt")?);
        db.write(|tx| {
            tx.execute(
                "UPDATE playlists SET created_at=?1, updated_at=?2, metadata_json=?3 WHERE id=?4",
                (c, u, metadata.to_string(), id),
            )?;
            Ok(())
        })?;
    }
    Ok(())
}
async fn hit(h: H, key: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..40 {
        frame(h, cx).await?;
        if cx.update(|a| {
            a.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(key)
                .is_some()
        }) {
            press(h, key, false, cx).await?;
            frame(h, cx).await?;
            return Ok(());
        }
    }
    anyhow::bail!("shelf control missing: {key}")
}
async fn query(h: H, v: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    hit(h, "playlist-library-search", cx).await?;
    key(h, "ctrl-a", cx)?;
    if v.is_empty() {
        key(h, "backspace", cx)?;
    } else {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let mut k = gpui::Keystroke::parse("a")?;
            k.key_char = Some(v.into());
            w.dispatch_keystroke(k, cx);
            Ok::<_, anyhow::Error>(())
        })??;
    }
    frame(h, cx).await
}
fn projected(h: H, cx: &mut AsyncApp) -> anyhow::Result<Vec<String>> {
    Ok(h.update(cx, |app, _, cx| {
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        app.local_pages
            .read(cx)
            .model
            .playlists
            .iter()
            .filter(|p| audit.elements.contains_key(&format!("pl-card-{}", p.id)))
            .map(|p| p.title.clone())
            .collect()
    })?)
}
async fn state(
    h: H,
    out: &Path,
    name: &str,
    expected: &[&str],
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    for _ in 0..45 {
        frame(h, cx).await?;
        if projected(h, cx)? == expected {
            break;
        }
    }
    let titles = projected(h, cx)?;
    anyhow::ensure!(
        titles == expected,
        "{name} expected {expected:?}, saw {titles:?}"
    );
    shot(h, out, name, cx)?;
    h.update(cx,|app,_,cx| {let m=&app.local_pages.read(cx).model; let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
 let rects=audit.elements.iter().filter(|(k,_)|k.starts_with("pl-") || k.as_str()=="playlist-library-search").collect::<std::collections::BTreeMap<_,_>>();
 std::fs::write(out.join(format!("{name}-shelf.json")),serde_json::to_vec_pretty(&json!({"titles":titles,"cards":m.playlists,"query":m.playlist_search_query,"rects":rects})).unwrap())})??;
    Ok(())
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let result = run(h, out, rt, cx).await;
    if result.is_err() {
        let _ = shot(h, out, "shelf-failure", cx);
    }
    fs::write(
        out.join("shelf-run.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":result.is_ok(),"error":result.as_ref().err().map(|e|format!("{e:#}"))}),
        )?,
    )?;
    h.update(cx, |_, w, _| w.remove_window())?;
    result
}
async fn run(h: H, out: &Path, rt: &Arc<TwilightRuntime>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    frame(h, cx).await?;
    if !h.update(cx, |app, _, cx| app.shell.read(cx).model.menu_open)? {
        hit(h, "tb-menu", cx).await?;
    }
    let initial = ["冬夜采样", "我收藏的音乐", "电台拾音", "夜车录音"];
    state(h, out, "shelf-all", &initial, cx).await?;
    for (text, name, expected) in [
        (" 夜车 ", "shelf-search-name", vec!["夜车录音"]),
        ("聚合", "shelf-search-kind", vec!["冬夜采样"]),
        ("m3u", "shelf-search-source", vec!["电台拾音"]),
        ("__无此歌单__", "shelf-search-empty", vec![]),
    ] {
        query(h, text, cx).await?;
        state(h, out, name, &expected, cx).await?;
    }
    query(h, "", cx).await?;
    hit(h, "pl-pin-shelf-mix", cx).await?;
    for _ in 0..45 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| {
            app.local_pages
                .read(cx)
                .model
                .playlists
                .iter()
                .any(|p| p.id == "shelf-mix" && !p.pinned)
        })? {
            break;
        }
    }
    anyhow::ensure!(h.update(cx, |app, _, cx| {
        app.local_pages
            .read(cx)
            .model
            .playlists
            .iter()
            .any(|p| p.id == "shelf-mix" && !p.pinned)
    })?);
    state(h, out, "shelf-unpinned", &initial, cx).await?;
    hit(h, "pl-pin-shelf-mix", cx).await?;
    for _ in 0..45 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| {
            app.local_pages
                .read(cx)
                .model
                .playlists
                .iter()
                .any(|p| p.id == "shelf-mix" && p.pinned)
        })? {
            break;
        }
    }
    state(h, out, "shelf-pinned", &initial, cx).await?;
    hit(h, "pl-card-shelf-manual", cx).await?;
    for _ in 0..45 {
        frame(h, cx).await?;
        if cx.update(|a| {
            a.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key("playlist-repair-folder")
        }) {
            break;
        }
    }
    anyhow::ensure!(
        cx.update(|a| a
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .contains_key("playlist-repair-folder")),
        "missing per-playlist repair entry"
    );
    let view = h
        .update(cx, |app, _, _| app.playlist_view.clone())?
        .ok_or_else(|| anyhow::anyhow!("missing manual view"))?;
    anyhow::ensure!(
        view.playlist.item_count == 2 && view.entry_ids.len() == 1,
        "two stored refs, one resolved music-library row"
    );
    let selected =
        twilight_core::twilight_db::manual_members::Members::capture(rt.app().db(), &view, 0, &[])?;
    anyhow::ensure!(selected.snapshots()?[0]["id"] == "a1");
    anyhow::ensure!(
        twilight_core::twilight_db::manual_members::Members::capture(rt.app().db(), &view, 1, &[])
            .is_err()
    );
    shot(h, out, "shelf-manual-repair-entry", cx)?;
    h.update(cx, |app, _, cx| {
        app.navigate_page_root("playlists", false, cx)
    })?;
    hit(h, "pl-delete-shelf-manual", cx).await?;
    shot(h, out, "shelf-delete-confirm", cx)?;
    hit(h, "dlg-cancel", cx).await?;
    state(h, out, "shelf-delete-cancelled", &initial, cx).await?;
    hit(h, "pl-delete-pl_favorites", cx).await?;
    hit(h, "dlg-confirm", cx).await?;
    for _ in 0..40 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            v.dialogs_host.read(cx).model.active_dialog.is_none()
        })? {
            break;
        }
    }
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .active_dialog
            .is_none())?,
        "default delete must return unchanged to shelf"
    );
    state(h, out, "shelf-favorite-protected", &initial, cx).await?;
    hit(h, "pl-delete-shelf-external", cx).await?;
    hit(h, "dlg-confirm", cx).await?;
    let final_order = ["冬夜采样", "我收藏的音乐", "夜车录音"];
    state(h, out, "shelf-deleted", &final_order, cx).await?;
    h.update(cx, |app, _, cx| {
        app.navigate_page_root("allSongs", false, cx)
    })?;
    hit(h, "catalog-tools-trigger", cx).await?;
    hit(h, "catalog-tools-音乐库整理", cx).await?;
    hit(h, "library-inbox-tools", cx).await?;
    hit(h, "playlist-repair-open", cx).await?;
    for _ in 0..50 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| {
            app.local_pages
                .read(cx)
                .model
                .maintenance
                .playlist_repair_candidates
                .iter()
                .any(|p| p.id == "shelf-manual" && p.missing_count > 0)
        })? {
            break;
        }
    }
    anyhow::ensure!(
        h.update(cx, |app, _, cx| app
            .local_pages
            .read(cx)
            .model
            .maintenance
            .playlist_repair_candidates
            .iter()
            .any(|p| p.id == "shelf-manual" && p.missing_count > 0))?,
        "cross-playlist repair must list the missing fixture member"
    );
    shot(h, out, "shelf-workbench-repair", cx)?;
    let persisted = personal::list_playlists(rt.app().db())?;
    anyhow::ensure!(
        persisted.len() == 3
            && persisted.iter().any(|p| p.is_favorites_backing)
            && !persisted.iter().any(|p| p.id == "shelf-external")
    );
    fs::write(
        out.join("shelf-result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"initial":initial,"final":final_order,"persisted":persisted.iter().map(|p|json!({"id":p.id,"name":p.name,"kind":p.kind,"count":p.item_count,"pinned":serde_json::from_str::<serde_json::Value>(&p.metadata_json).ok().and_then(|v|v.get("pinnedAt").cloned())})).collect::<Vec<_>>()}),
        )?,
    )?;
    Ok(())
}
