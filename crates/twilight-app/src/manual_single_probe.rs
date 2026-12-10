//! Real production single-track actions with an isolated, deterministic provider.
use super::*;
use db::library::{self, TrackPatch};
const PLUGIN: &str = "com.example.manual-single";
pub(super) fn prepare(profile: &Path) -> anyhow::Result<()> {
    let plugin = profile.join("data").join("plugins").join(PLUGIN);
    fs::create_dir_all(&plugin)?;
    fs::write(plugin.join("plugin.json"),json!({"id":PLUGIN,"name":"Track matching fixture","version":"1.0.0","description":"Test","author":"QA","license":"MIT","type":["provider"],"main":"index.js","apiVersion":4,"engines":{"twilightEcho":">=0.20.0"},"permissions":["network"]}).to_string())?;
    fs::write(
        plugin.join("index.js"),
        r#"module.exports={async activate(ctx){await ctx.twilight.mediaProviders.register({id:'fixture',name:'Fixture source',capabilities:['search'],async searchSongs(query){
        const local=query.includes('Daybreak');const title=local?'01 · Daybreak':'Tide';const artist=local?'Mira Chen':'Nils Mori';
        return {items:[{id:'fixture:wrong',source:'fixture',title,artist:'Other artist',album:'Wrong edition',duration:183,filePath:'fixture:wrong'},{id:local?'fixture:daybreak':'fixture:tide',source:'fixture',title,artist,album:'Matched album',genre:'Jazz',duration:183,filePath:local?'fixture:daybreak':'fixture:tide',fileName:'',size:0,cover:null,lyrics:'[00:00] Provider line',format:'FLAC',sampleRate:48000,bitDepth:24}],total:2};
    }});}}"#,
    )?;
    Ok(())
}
pub(super) fn seed(rt: &Arc<TwilightRuntime>, io: &tokio::runtime::Runtime) -> anyhow::Result<()> {
    io.block_on(async {
        rt.plugin_manager().discover_plugins().await?;
        rt.set_plugin_enabled(PLUGIN, true).await?;
        rt.plugin_manager().ensure_plugin_active(PLUGIN).await?;
        Ok::<_, anyhow::Error>(())
    })?;
    library::patch_track(
        rt.app().db(),
        "a1",
        &TrackPatch {
            album: Some("Unknown".into()),
            ..Default::default()
        },
    )?;
    rt.app().db().write(|tx|{tx.execute("INSERT INTO track_ext(track_id,source_payload_json) VALUES('a1',?1) ON CONFLICT(track_id) DO UPDATE SET source_payload_json=excluded.source_payload_json",[json!({"lyrics":"[00:00] Embedded line","lyricsSource":"embedded","custom":"keep"}).to_string()])?;Ok(())})?;
    let local = library::get_track_by_id(rt.app().db(), "a1")?.unwrap();
    let values = [
        json!({"id":"old:tide","source":"old","title":"Tide","artist":"Nils Mori","album":"Selected memories","duration":183,"filePath":"","format":"FLAC","sampleRate":48000,"bitDepth":24}),
        rt.app()
            .db()
            .read(|c| db::music_search::track_data(c, &local))?,
    ];
    let rows = values
        .into_iter()
        .enumerate()
        .map(|(i, v)| personal::PlaylistItemInput {
            entry_id: Some(format!("single-{i}")),
            track_id: v["id"].as_str().unwrap().into(),
            source: v["source"].as_str().unwrap().into(),
            file_path: v["filePath"].as_str().unwrap_or("").into(),
            snapshot_json: Some(v.to_string()),
            added_at: 1,
        })
        .collect::<Vec<_>>();
    for (id, name) in [("source", "Track actions"), ("target", "Other references")] {
        personal::upsert_playlist(
            rt.app().db(),
            id,
            name,
            "manual",
            "",
            None,
            false,
            None,
            None,
            &rows,
        )?;
    }
    // These capture fixtures share Electron's frozen clock and insertion order.
    // Its missing updatedAt falls back to createdAt; native stores both as epoch ms.
    rt.app().db().write(|tx| {
        for (id, stamp) in [("source","2026-11-24T00:00:00.000Z"),("target","2026-11-23T00:00:00.000Z"),("pl_favorites","2026-11-25T00:00:00.000Z")] {
            let at = chrono::DateTime::parse_from_rfc3339(stamp).expect("fixture UTC").timestamp_millis();
            tx.execute("UPDATE playlists SET created_at=?1,updated_at=?1 WHERE id=?2",(at,id))?;
        }
        Ok(())
    })?;
    rt.app().update_settings(|s| {
        s.track_activation_mode = twilight_core::TrackActivationMode::DoubleClick;
        s.player_bar = Some(json!({"mode":"compact","modeSource":"user","visibility":"visible"}));
    })?;
    Ok(())
}
async fn context(h: H, index: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements
            [&format!("sl-row-{index}")][0];
        let position = gpui::point(px(b[0] + 8.), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position,
                button: gpui::MouseButton::Right,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                position,
                button: gpui::MouseButton::Right,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    ready(h, cx).await
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    context(h, 0, cx).await?;
    shot(h, out, "single-online-menu", cx)?;
    menu(h, "manual:rematch", cx).await?;
    anyhow::ensure!(
        personal::get_playlist_items(rt.app().db(), "source")?[0].track_id == "fixture:tide"
    );
    anyhow::ensure!(
        personal::get_playlist_items(rt.app().db(), "target")?[0].track_id == "fixture:tide"
    );
    shot(h, out, "single-rematched", cx)?;
    press(h, "sl-row-0-title", false, cx).await?;
    ready(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v.dialogs_host.read(cx).model.active_dialog
            == Some(DialogKind::TrackInfo))?
    );
    press(h, "ti-credits-refresh", false, cx).await?;
    ready(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        let info = &v.dialogs_host.read(cx).model.track_info;
        info.recording.selection.provider == "fixture"
            && info.recording.selection.total == 0
            && info.recording.error.is_none()
    })?);
    shot(h, out, "single-online-info", cx)?;
    key(h, "escape", cx)?;
    ready(h, cx).await?;
    for (link, expected, capture) in [
        ("sl-row-0-album", "Fixture source 不支持打开专辑详情", "single-online-album"),
        ("sl-row-0-artist", "当前音源暂不支持歌手详情", "single-online-artist"),
    ] {
        press(h, link, false, cx).await?;
        let notified = |cx: &mut AsyncApp| h.update(cx, |v, _, cx| {
            v.shell.read(cx).model.active_page_id == "playlists"
                && v.local_pages.read(cx).model.maintenance.playlist_action_notice.as_deref() == Some(expected)
        });
        for _ in 0..100 {
            if notified(cx)? { break; }
            frame(h, cx).await?;
        }
        anyhow::ensure!(notified(cx)?, "{link}: unsupported credit should stay in the playlist with a notice");
        shot(h, out, capture, cx)?;
    }
    h.update(cx, |v, _, cx| {
        v.navigate_page_root("playlists", false, cx);
        v.open_saved_playlist("source".into(), true, cx)
    })?;
    ready(h, cx).await?;
    context(h, 1, cx).await?;
    shot(h, out, "single-local-menu", cx)?;
    menu(h, "manual:metadata-rematch", cx).await?;
    let local = library::get_track_by_id(rt.app().db(), "a1")?.unwrap();
    let before = library::metadata_match::read(rt.app().db(), "a1", local.version)?;
    anyhow::ensure!(
        before["album"] == "Matched album"
            && before["metadataMatch"]["trackId"] == "fixture:daybreak"
            && before["lyrics"] == "[00:00] Embedded line"
    );
    shot(h, out, "single-metadata-matched", cx)?;
    context(h, 1, cx).await?;
    shot(h, out, "single-metadata-clear-menu", cx)?;
    menu(h, "manual:metadata-clear", cx).await?;
    let local = library::get_track_by_id(rt.app().db(), "a1")?.unwrap();
    let after = library::metadata_match::read(rt.app().db(), "a1", local.version)?;
    anyhow::ensure!(
        after["metadataMatch"].is_null()
            && after["album"] == "Matched album"
            && after["lyrics"] == before["lyrics"]
    );
    shot(h, out, "single-metadata-cleared", cx)?;
    press(h, "sl-row-1-title", false, cx).await?;
    ready(h, cx).await?;
    shot(h, out, "single-local-info", cx)?;
    key(h, "escape", cx)?;
    ready(h, cx).await?;
    crate::app_controller::catalog_table_probe::pointer(h, 1, cx)?;
    frame(h, cx).await?;
    key(h, "ctrl-a", cx)?;
    ready(h, cx).await?;
    shot(h, out, "single-local-selection", cx)?;
    press(h, "sl-bulk-loudness", false, cx).await?;
    ready(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v.dialogs_host.read(cx).model.active_dialog
            == Some(DialogKind::LibraryLoudness))?
    );
    shot(h, out, "single-local-loudness", cx)?;
    key(h, "escape", cx)?;
    ready(h, cx).await?;
    press(h, "sl-bulk-remove", false, cx).await?;
    ready(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, _| v.removal.surface.is_some())?);
    shot(h, out, "single-local-removal", cx)?;
    press(h, "removal-cancel", false, cx).await?;
    ready(h, cx).await?;
    press(h, "sl-bulk-trash", false, cx).await?;
    ready(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, _| v.removal.surface.is_some())?);
    shot(h, out, "single-local-trash", cx)?;
    press(h, "removal-cancel", false, cx).await?;
    ready(h, cx).await?;
    press(h, "sl-bulk-tags", false, cx).await?;
    ready(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        v.local_pages
            .read(cx)
            .model
            .maintenance
            .tag_writer_selected_ids
            == ["a1"]
    })?);
    shot(h, out, "single-local-tags", cx)?;
    h.update(cx, |v, _, cx| {
        v.navigate_page_root("playlists", false, cx);
        v.open_saved_playlist("source".into(), true, cx)
    })?;
    ready(h, cx).await?;
    context(h, 1, cx).await?;
    let version = local.version;
    library::patch_track(
        rt.app().db(),
        "a1",
        &TrackPatch {
            title: Some("Edited during menu".into()),
            ..Default::default()
        },
    )?;
    menu(h, "manual:metadata-rematch", cx).await?;
    let local = library::get_track_by_id(rt.app().db(), "a1")?.unwrap();
    anyhow::ensure!(local.version == version + 1 && local.title == "Edited during menu");
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        v.local_pages
            .read(cx)
            .model
            .maintenance
            .playlist_action_notice
            .as_deref()
            == Some("曲目已变化，请重新打开元数据匹配")
    })?);
    shot(h, out, "single-metadata-stale", cx)?;
    context(h, 0, cx).await?;
    menu(h, "manual:appearance", cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, _| {
        v.shared.lock().unwrap().appearance_workspace.studio_domain
            == twilight_ui::workspaces::appearance_workspace::ThemeStudioDomain::Library
    })?);
    shot(h, out, "single-library-appearance", cx)?;
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(
            &json!({"hidden":true,"sourceRematched":true,"allReferencesChanged":true,"onlineTitleInfo":true,"onlineEmptyCreditsRefreshed":true,"onlineAlbumError":true,"onlineArtistUnavailable":true,"localSelectionTools":true,"metadataBefore":before,"metadataAfterClear":after,"staleVersionRejected":true,"staleNotice":"曲目已变化，请重新打开元数据匹配","appearanceDomain":"library"}),
        )?,
    )?;
    Ok(())
}
