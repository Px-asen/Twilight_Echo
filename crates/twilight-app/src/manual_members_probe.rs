//! Hidden production SongList selection actions and retained SQLite receipts.
use super::live_route_probe::press;
use super::lyrics_settings_probe::{frame as native_frame, hidden, key};
use super::*;
use gpui::AsyncApp;
use serde_json::json;
use std::path::Path;
use twilight_core::twilight_db::{self as db, personal};
#[path="history_disclosure_probe.rs"] mod history_disclosure;
#[path="notice_motion_probe.rs"] mod notices;
#[path="catalog_context_actions_probe.rs"] mod library_actions;
#[path="catalog_keyboard_probe.rs"] mod catalog_keyboard;
#[path = "dialog_motion_probe.rs"]
mod motion;
#[path = "manual_controls_probe.rs"]
mod controls;
#[path = "manual_single_probe.rs"]
mod single;
#[path = "manual_export_probe.rs"]
mod export;
#[path = "playlist_library_probe.rs"]
mod playlist_library;
#[path = "inbox_files_probe.rs"]
mod inbox_files;
#[path = "track_info_probe.rs"]
mod track_info;
type H = WindowHandle<TwilightDesktopApp>;
async fn frame(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update(|cx| {
        cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| a.elements.clear())
    });
    native_frame(h, cx).await
}
async fn scroll(h: H, delta: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(px(800.), px(540.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}

pub(super) fn seed(rt: &TwilightRuntime) -> anyhow::Result<()> {
    let rows=(0..408).map(|i|{
        let id=format!("mock:{i}");let title=format!("{:03} · Tide",if i==2{2}else{i+1});
        let value=json!({"id":id,"title":title,"artist":if i==1{"Mira Chen"}else{"Nils Mori"},"album":"Selected memories","duration":123,"source":"mock","filePath":"","fileName":"","format":"flac","sampleRate":48000,"bitDepth":24,"cover":null,"lyrics":null,"size":0,"addedAt":1764057600000i64+i});
        personal::PlaylistItemInput{entry_id:Some(format!("member-{i}")),track_id:id,source:"mock".into(),file_path:String::new(),snapshot_json:Some(value.to_string()),added_at:1764057600000+i}
    }).collect::<Vec<_>>();
    for (id, name, items) in [
        ("source", "Manual selection", rows.as_slice()),
        ("target", "Target playlist", &[][..]),
    ] {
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
            items,
        )?;
    }
    rt.app().db().write(|tx|{tx.execute("INSERT INTO playlists(id,name,kind,created_at,updated_at,metadata_json) VALUES('imported','Imported target','imported',1,1,?1)",[json!({"imported":{"version":1,"generation":"initial","membershipRevision":0,"importedAt":"2026-11-25","source":{"kind":"platform","platform":"mock","playlistId":"fixture","label":"Mock"},"complete":true,"entries":[]}}).to_string()])?;Ok(())})?;
    rt.app().update_settings(|s| {
        s.track_activation_mode = twilight_core::TrackActivationMode::DoubleClick;
        s.player_bar = Some(json!({"mode":"compact","modeSource":"user","visibility":"visible"}));
    })?;
    Ok(())
}
pub(super) fn seed_shelf(rt: &Arc<TwilightRuntime>) -> anyhow::Result<()> {
    playlist_library::seed(rt)
}
async fn ready(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..20 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            !v.manual_members.running
                && !v.dialogs_host.read(cx).model.playlist_save_pending
                && v.local_pages.read(cx).library_rows.is_some()
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("manual action did not settle")
}
fn shot(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{
        hidden(w)?;w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        let rt=v.runtime.as_ref().unwrap();let p=v.local_pages.read(cx);
        let playlists=personal::list_playlists(rt.app().db())?.into_iter().map(|p|Ok(json!({"id":p.id,"name":p.name,"items":personal::get_playlist_items(rt.app().db(),&p.id)?}))).collect::<anyhow::Result<Vec<_>>>()?;
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({"hidden":true,"selection":p.selection.selected_ranges,"selected":p.selection.selected_count(),"rows":p.library_rows.as_ref().map(|r|r.total),"playlists":playlists,"dialog":format!("{:?}",v.dialogs_host.read(cx).model.active_dialog),"error":v.dialogs_host.read(cx).model.playlist_dialog_error,"audit":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
async fn menu(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    use twilight_ui::ContextMenuEntry as E;
    let found = h
        .update(cx, |v, _, cx| {
            let p = v.local_pages.read(cx);
            let (_, entries) = p.context_menu.as_ref()?;
            for (i, e) in entries.iter().enumerate() {
                match e {
                    E::Action { id: k, .. } if k.as_ref() == id => return Some((i, None)),
                    E::Submenu { entries, .. } => {
                        if let Some(n) = entries
                            .iter()
                            .position(|e| matches!(e,E::Action{id:k,..} if k.as_ref()==id))
                        {
                            return Some((i, Some(n)));
                        }
                    }
                    _ => {}
                }
            }
            None
        })?
        .ok_or_else(|| anyhow::anyhow!("missing menu {id}"))?;
    if let Some(n) = found.1 {
        press(
            h,
            &format!("library-context-submenu-{}", found.0),
            false,
            cx,
        )
        .await?;
        frame(h, cx).await?;
        let child_key=format!("library-context-child-{}-item-{n}",found.0);
        let shown=cx.update(|a|a.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key(&child_key));
        if (!shown || id=="manual:add:imported")
            && let Some(path)=std::env::var_os("TWILIGHT_GPUI_PROFILE").map(PathBuf::from)
            && let Some(out)=path.parent() { shot(h,out,if shown {"manual-submenu-add"}else{"manual-submenu-failure"},cx)?; }
        press(
            h,
            &format!("library-context-child-{}-item-{n}", found.0),
            false,
            cx,
        )
        .await?;
    } else {
        press(h, &format!("library-context-item-{}", found.0), false, cx).await?;
    }
    ready(h, cx).await
}
async fn select_all(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    super::catalog_table_probe::pointer(h, 1, cx)?;
    frame(h, cx).await?;
    key(h, "ctrl-a", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .local_pages
            .read(cx)
            .selection
            .selected_count())?
            == 408,
        "Ctrl+A did not select all 408"
    );
    Ok(())
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("profile-")
        .tempdir_in(&out)?
        .keep();
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let shelf_mode = std::env::var_os("TWILIGHT_GPUI_PLAYLIST_SHELF").is_some();
    let single_mode = std::env::var_os("TWILIGHT_GPUI_MANUAL_SINGLE").is_some();
    let info_mode = std::env::var_os("TWILIGHT_GPUI_TRACK_INFO").is_some();
    let export_mode = std::env::var_os("TWILIGHT_GPUI_MANUAL_EXPORT").is_some();
    let import_choices=std::env::var_os("TWILIGHT_GPUI_IMPORT_CHOICES").is_some();
    let locator=std::env::var_os("TWILIGHT_GPUI_CATALOG_LOCATOR").is_some();
    let collection_actions=std::env::var_os("TWILIGHT_GPUI_COLLECTION_ACTIONS").is_some();
    let catalog_actions=std::env::var_os("TWILIGHT_GPUI_CATALOG_ACTIONS").is_some();
    if single_mode || catalog_actions || collection_actions {
        single::prepare(&profile)?;
    }
    let motion_only=import_choices || std::env::var_os("TWILIGHT_GPUI_HISTORY_DISCLOSURE").is_some() || std::env::var_os("TWILIGHT_GPUI_DIALOG_MOTION").is_some() || std::env::var_os("TWILIGHT_GPUI_NOTICE_MOTION").is_some() || std::env::var_os("TWILIGHT_GPUI_CATALOG_KEYBOARD").is_some();
    let rt = if motion_only {
        // These probes need the real application, store and page, not an audio host.
        let mut config=twilight_core::TwilightRuntimeConfig::isolated(&profile,None);
        config.auto_activate_bundled_providers=false;config.bundled_plugins_dir=Some(profile.join("absent"));
        let rt=TwilightRuntime::new(config)?;
        io.block_on(rt.choose_metadata_setup(false))?;
        rt.app().update_settings(|s|{s.theme=ThemeMode::Light;s.window_transparency=false;s.onboarding_completed=true;
            s.watch_library=false;s.online_lyrics_fallback=false;s.smtc_enabled=false;})?;
        rt
    }else{super::builtins_probe::init(&profile, ThemeMode::Light, false, &io)?};
    if import_choices{}else if locator{library_actions::locator::seed(&rt,&profile)?;}else if catalog_actions||collection_actions{library_actions::seed(&rt,&io,&profile)?;if collection_actions{library_actions::collection_scope::seed(&rt,&profile)?;}} else if shelf_mode { playlist_library::seed(&rt)?; } else if single_mode {
        single::seed(&rt, &io)?;
    } else if export_mode {
        export::seed(&rt)?;
    } else {
        seed(&rt)?;
    }
    let files_mode = std::env::var_os("TWILIGHT_GPUI_INBOX_FILES").is_some();
    if files_mode { inbox_files::seed(&rt)?; }
    if info_mode {
        track_info::seed(&rt)?;
    }
    let ret = Arc::new(Mutex::new(None));
    let done = ret.clone();
    let lifecycle_out = out.clone();
    let shutdown = rt.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish(cx);
        cx.spawn(async move|cx|{let job=async{
            let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.),px(0.)),size(px(1264.),px(727.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);if import_choices{v.navigate_page_root("playlists",true,cx)}else if catalog_actions||collection_actions||locator{v.navigate_page_root("allSongs",true,cx)}else if shelf_mode {v.navigate_page_root("playlists",false,cx)} else {v.navigate_to_page("playlists",cx);v.open_saved_playlist("source".into(),true,cx);}v}))})?;
            if import_choices{return library_actions::import_choices::run(h,&out,&rt,cx).await;}
            if locator{return library_actions::locator::run(h,&out,&rt,cx).await;}
            if collection_actions{return library_actions::collection_scope::run(h,&out,&rt,cx).await;}
            if catalog_actions{return library_actions::run(h,&out,&rt,cx).await;}
            if std::env::var_os("TWILIGHT_GPUI_HISTORY_DISCLOSURE").is_some(){history_disclosure::run(h,&out,&rt,cx).await?;return Ok(());}
            if std::env::var_os("TWILIGHT_GPUI_NOTICE_MOTION").is_some(){notices::run(h,&out,&rt,cx).await?;return Ok(());}
            if std::env::var_os("TWILIGHT_GPUI_DIALOG_MOTION").is_some(){motion::run(h,&out,&rt,cx).await?;return Ok(());}
            if std::env::var_os("TWILIGHT_GPUI_CATALOG_KEYBOARD").is_some(){catalog_keyboard::run(h,&out,&rt,cx).await?;return Ok(());}
            if shelf_mode {playlist_library::exercise(h,&out,&rt,cx).await?;return Ok(());}
            ready(h,cx).await?;
            if std::env::var_os("TWILIGHT_GPUI_UNIFIED_PICKER").is_none(){press(h,"tb-menu",false,cx).await?;}
            frame(h,cx).await?;shot(h,&out,"manual-initial",cx)?;
            if export_mode {export::exercise(h,&out,&rt,cx).await?;return Ok(());}
            if files_mode {inbox_files::exercise(h,&out,&rt,cx).await?;return Ok(());}
            if info_mode {track_info::exercise(h,&out,&rt,cx).await?;return Ok(());}
            if single_mode {single::exercise(h,&out,&rt,cx).await?;return Ok(());}
            if std::env::var_os("TWILIGHT_GPUI_UNIFIED_PICKER").is_some(){
                h.update(cx,|v,_,cx|v.handle_local_action(LocalPagesAction::SelectWholeCatalog,cx))?;
                frame(h,cx).await?;
                shot(h,&out,"picker-batch",cx)?;
                anyhow::ensure!(h.update(cx,|v,_,cx|v.local_pages.read(cx).selection.selected_count())?==408);
                press(h,"manual-batch-pick",false,cx).await?;
                for _ in 0..90 {
                    frame(h,cx).await?;
                    if cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("pl-pick:imported")){break;}
                }
                shot(h,&out,"picker-open",cx)?;
                press(h,"pl-pick:imported",false,cx).await?;
                frame(h,cx).await?;
                shot(h,&out,"picker-selected",cx)?;
                press(h,"playlist-picker-confirm",false,cx).await?;
                for _ in 0..100 {
                    frame(h,cx).await?;
                    if personal::get_playlist_items(rt.app().db(),"imported")?.len()==408{break;}
                }
                frame(h,cx).await?;
                shot(h,&out,"picker-result",cx)?;
                anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"imported")?.len()==408,"batch truncated");
                press(h,"playlist-picker-confirm",false,cx).await?;
                frame(h,cx).await?;
                h.update(cx,|v,_,cx|v.handle_local_action(LocalPagesAction::ContextCommand("playlist:history".into()),cx))?;
                frame(h,cx).await?;
                shot(h,&out,"playlist-history",cx)?;
                let key=twilight_core::twilight_db::playlist_history::list(rt.app().db())?[0].id;
                press(h,&format!("pl-tool-{key}"),false,cx).await?;
                for _ in 0..90 {
                    frame(h,cx).await?;
                    if personal::get_playlist_items(rt.app().db(),"imported")?.is_empty(){break}
                }
                anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"imported")?.is_empty(),"undo did not restore the empty list");
                frame(h,cx).await?;
                h.update(cx,|v,_,cx|v.handle_local_action(LocalPagesAction::ContextCommand("playlist:edit".into()),cx))?;
                frame(h,cx).await?;
                shot(h,&out,"playlist-editor",cx)?;
                press(h,"pl-tool-close",false,cx).await?;
                return Ok(())
            }
            controls::run(h,&out,&rt,cx).await?;
            scroll(h,-16000.,cx).await?;shot(h,&out,"manual-middle",cx)?;
            anyhow::ensure!(cx.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().elements.keys().any(|k|k.strip_prefix("sl-row-").and_then(|s|s.parse::<usize>().ok()).is_some_and(|i|i>200))),"virtual page did not reach rows after 200");
            scroll(h,40000.,cx).await?;
            select_all(h,cx).await?;shot(h,&out,"manual-selected",cx)?;
            controls::context(h,cx).await?;shot(h,&out,"manual-context",cx)?;
            menu(h,"manual:add:imported",cx).await?;
            anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"imported")?.len()==408,"imported batch truncated");shot(h,&out,"manual-added",cx)?;
            select_all(h,cx).await?;controls::context(h,cx).await?;menu(h,"manual:create",cx).await?;
            cx.update_window(h.into(),|_,w,cx|{hidden(w)?;let mut k=gpui::Keystroke::parse("a")?;k.key_char=Some("Recovered selection".into());w.dispatch_keystroke(k,cx);Ok::<_,anyhow::Error>(())})??;frame(h,cx).await?;
            anyhow::ensure!(h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.playlist_name_input.clone())?=="Recovered selection","create name input did not receive native text");shot(h,&out,"manual-create",cx)?;
            rt.app().db().write(|tx|{tx.execute_batch("CREATE TRIGGER manual_probe_failure BEFORE INSERT ON playlist_items BEGIN SELECT RAISE(ABORT,'fixture write failure'); END")?;Ok(())})?;
            press(h,"dlg-confirm",false,cx).await?;ready(h,cx).await?;
            anyhow::ensure!(h.update(cx,|v,_,cx|!v.dialogs_host.read(cx).model.playlist_dialog_error.is_empty())?);shot(h,&out,"manual-error",cx)?;
            anyhow::ensure!(personal::list_playlists(rt.app().db())?.iter().all(|p|p.name!="Recovered selection"));
            rt.app().db().write(|tx|{tx.execute_batch("DROP TRIGGER manual_probe_failure")?;Ok(())})?;
            press(h,"dlg-confirm",false,cx).await?;ready(h,cx).await?;
            let saved=personal::list_playlists(rt.app().db())?.into_iter().find(|p|p.name=="Recovered selection").ok_or_else(||anyhow::anyhow!("create retry missing"))?;
            anyhow::ensure!(personal::get_playlist_items(rt.app().db(),&saved.id)?.len()==408);shot(h,&out,"manual-created",cx)?;
            select_all(h,cx).await?;controls::context(h,cx).await?;menu(h,"manual:add:source",cx).await?;anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"source")?.len()==408);
            select_all(h,cx).await?;controls::context(h,cx).await?;menu(h,"manual:aggregate-create",cx).await?;frame(h,cx).await?;shot(h,&out,"manual-aggregate-cancel",cx)?;key(h,"escape",cx)?;ready(h,cx).await?;
            controls::context(h,cx).await?;menu(h,"manual:aggregate-create",cx).await?;
            cx.update_window(h.into(),|_,w,cx|{hidden(w)?;let mut k=gpui::Keystroke::parse("a")?;k.key_char=Some("Collected selection".into());w.dispatch_keystroke(k,cx);Ok::<_,anyhow::Error>(())})??;frame(h,cx).await?;shot(h,&out,"manual-aggregate-create",cx)?;
            rt.app().db().write(|tx|{tx.execute_batch("CREATE TRIGGER manual_aggregate_failure BEFORE INSERT ON playlist_items BEGIN SELECT RAISE(ABORT,'aggregate write failure');END")?;Ok(())})?;
            press(h,"dlg-confirm",false,cx).await?;ready(h,cx).await?;anyhow::ensure!(personal::list_playlists(rt.app().db())?.iter().all(|p|p.name!="Collected selection"));shot(h,&out,"manual-aggregate-error",cx)?;
            rt.app().db().write(|tx|{tx.execute_batch("DROP TRIGGER manual_aggregate_failure")?;Ok(())})?;
            press(h,"dlg-confirm",false,cx).await?;ready(h,cx).await?;let aggregate=personal::list_playlists(rt.app().db())?.into_iter().find(|p|p.name=="Collected selection").unwrap();anyhow::ensure!(aggregate.kind=="aggregate" && aggregate.item_count==408);shot(h,&out,"manual-aggregate-created",cx)?;
            select_all(h,cx).await?;controls::context(h,cx).await?;menu(h,&format!("manual:aggregate:{}",aggregate.id),cx).await?;anyhow::ensure!(personal::get_playlist_items(rt.app().db(),&aggregate.id)?.len()==408);shot(h,&out,"manual-aggregate-added",cx)?;
            select_all(h,cx).await?;controls::context(h,cx).await?;menu(h,"manual:add:pl_favorites",cx).await?;
            anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"pl_favorites")?.len()==408);shot(h,&out,"manual-favorited",cx)?;
            h.update(cx,|v,_,cx|v.open_saved_playlist("pl_favorites".into(),true,cx))?;ready(h,cx).await?;select_all(h,cx).await?;press(h,"manual-batch-remove",false,cx).await?;ready(h,cx).await?;
            anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"pl_favorites")?.is_empty());shot(h,&out,"manual-unfavorited",cx)?;
            h.update(cx,|v,_,cx|v.open_saved_playlist("source".into(),true,cx))?;ready(h,cx).await?;
            select_all(h,cx).await?;press(h,"manual-batch-move",false,cx).await?;ready(h,cx).await?;shot(h,&out,"manual-move-cancel",cx)?;key(h,"escape",cx)?;ready(h,cx).await?;
            anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"source")?.len()==408);
            press(h,"manual-batch-move",false,cx).await?;ready(h,cx).await?;press(h,"playlist-move-select",false,cx).await?;frame(h,cx).await?;
            let target=h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.playlist_move_choices.iter().position(|(id,_)|id=="target").unwrap())?;
            press(h,&format!("playlist-move-option-{target}"),false,cx).await?;frame(h,cx).await?;shot(h,&out,"manual-move-dialog",cx)?;
            rt.app().db().write(|tx|{tx.execute_batch("CREATE TRIGGER manual_move_failure BEFORE DELETE ON playlist_items WHEN OLD.playlist_id='source' BEGIN SELECT RAISE(ABORT,'move write failure');END")?;Ok(())})?;
            key(h,"enter",cx)?;ready(h,cx).await?;shot(h,&out,"manual-move-submitted",cx)?;anyhow::ensure!(h.update(cx,|v,_,cx|!v.dialogs_host.read(cx).model.playlist_dialog_error.is_empty())?);shot(h,&out,"manual-move-error",cx)?;
            anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"target")?.is_empty());
            rt.app().db().write(|tx|{tx.execute_batch("DROP TRIGGER manual_move_failure")?;Ok(())})?;key(h,"enter",cx)?;ready(h,cx).await?;
            anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"source")?.is_empty());anyhow::ensure!(personal::get_playlist_items(rt.app().db(),"target")?.len()==408);shot(h,&out,"manual-moved",cx)?;
            let reopened=db::TwilightDb::open(rt.app().db().path().ok_or_else(||anyhow::anyhow!("profile DB path"))?)?;anyhow::ensure!(personal::get_playlist_items(&reopened,"target")?.len()==408);
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"hidden":true,"rows":408,"source":"mock","sameTitleDifferentArtists":true,"importedCount":408,"createdCount":408,"movedCount":408,"favoriteAdded":408,"favoriteRemoved":408,"scrolledBeyond200":true,"failedCreateRolledBack":true,"restartedCount":408,"profile":profile}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;eprintln!("manual probe: result ready: {:?}",job.as_ref().err());let _=fs::write(out.join("probe-lifecycle.json"),serde_json::to_vec_pretty(&json!({"phase":"before-quit","error":job.as_ref().err().map(|e|format!("{e:#}"))})).unwrap());*done.lock().unwrap()=Some(job);cx.update(|cx|cx.quit());eprintln!("manual probe: quit requested");}).detach();
    });
    eprintln!("manual probe: app run returned");
    let _ = fs::write(
        lifecycle_out.join("probe-lifecycle.json"),
        br#"{"phase":"app-run-returned"}"#,
    );
    let shutdown_result = io.block_on(shutdown.shutdown_async());
    let _ = fs::write(
        lifecycle_out.join("probe-lifecycle.json"),
        serde_json::to_vec_pretty(
            &json!({"phase":"runtime-shutdown-complete","error":shutdown_result.as_ref().err().map(ToString::to_string)}),
        )?,
    );
    shutdown_result?;
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("missing manual result"))?
}
