//! Hidden native catalog run. Playback is fenced to Bridge PCM before any row can start it.
use super::lyrics_settings_probe::{click, frame, hidden, key};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use std::{io::Write, path::Path};
use twilight_core::twilight_db::{self, library::TrackInput};
type H = WindowHandle<TwilightDesktopApp>;
fn seed(rt: &TwilightRuntime, p: &Path) -> anyhow::Result<()> {
    let raw: Vec<(String, String, String, String, u32, u16, u32)> = serde_json::from_str(
        include_str!("../../../scripts/fixtures/catalog-table-tracks.json"),
    )?;
    let mut tracks = Vec::new();
    for (id, title, artist, album, rate, bits, seconds) in raw {
        let file = p.join(format!("{id}.wav"));
        let bytes_per_sample = bits / 8;
        let bytes = rate * seconds * u32::from(bytes_per_sample);
        let mut f = fs::File::create(&file)?;
        f.write_all(b"RIFF")?;
        f.write_all(&(36 + bytes).to_le_bytes())?;
        f.write_all(b"WAVEfmt ")?;
        f.write_all(&16u32.to_le_bytes())?;
        f.write_all(&1u16.to_le_bytes())?;
        f.write_all(&1u16.to_le_bytes())?;
        f.write_all(&rate.to_le_bytes())?;
        f.write_all(&(rate * u32::from(bytes_per_sample)).to_le_bytes())?;
        f.write_all(&bytes_per_sample.to_le_bytes())?;
        f.write_all(&bits.to_le_bytes())?;
        f.write_all(b"data")?;
        f.write_all(&bytes.to_le_bytes())?;
        f.set_len(44 + u64::from(bytes))?;
        tracks.push(TrackInput {
            id,
            title,
            artist,
            album,
            file_path: file.to_string_lossy().into_owned(),
            source: "local".into(),
            duration: seconds.into(),
            sample_rate: Some(i64::from(rate)),
            bits_per_sample: Some(i64::from(bits)),
            codec: "WAV".into(),
            is_lossless: true,
            ..Default::default()
        });
    }
    twilight_db::library::upsert_tracks(rt.app().db(), &tracks)?;
    Ok(())
}
pub(super) fn pointer(h: H, i: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click_row(h, i, gpui::MouseButton::Left, false, cx)
}
fn click_row(h: H, i: usize, button: gpui::MouseButton, control: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let b =
            cx.global::<twilight_ui::audit::NativeUiAudit>().elements[&format!("sl-row-{i}")][0];
        let pos = gpui::point(px(b[0] + 8.), px(b[1] + b[3] / 2.));
        if control || button == gpui::MouseButton::Right {
            anyhow::ensure!(pos.y > px(40.) && pos.y < w.viewport_size().height - px(90.),
                "row {i} is covered or outside the viewport: {b:?}");
        }
        let modifiers = gpui::Modifiers { control, ..Default::default() };
        w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
            position: pos, modifiers, ..Default::default()
        }), cx);
        for down in [true, false] {
            if down {
                w.dispatch_event(
                    gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                        position: pos,
                        modifiers,
                        button,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            } else {
                w.dispatch_event(
                    gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                        position: pos,
                        modifiers,
                        button,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            }
        }
        Ok::<_, anyhow::Error>(())
    })?
}
fn snap(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx,|v,w,cx|{
        hidden(w)?;let p=v.local_pages.read(cx);let src=p.library_rows.as_ref().ok_or_else(||anyhow::anyhow!("table not connected"))?;
        let ids=(src.read)(0..src.total).map_err(|e|anyhow::anyhow!("{e:?}"))?.into_iter().map(|(_,r)|r.id).collect::<Vec<_>>();
        let data=json!({"ids":ids,"selected":p.selection.selected_ranges,"filters":p.model.catalog_view,"hidden":true,
            "row0":cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("sl-row-0"),
            "viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]});
        w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;
        fs::write(out.join(format!("native-{name}.json")),serde_json::to_vec_pretty(&data)?)?;Ok(data)
    })?
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    run_impl(out, Probe::Table)
}
pub fn run_removal(out: PathBuf) -> anyhow::Result<()> {
    run_impl(out, Probe::Removal)
}
pub fn run_artist_credits(out: PathBuf) -> anyhow::Result<()> {
    run_impl(out, Probe::ArtistCredits)
}
pub fn run_cover_scroll(out: PathBuf) -> anyhow::Result<()> {
    run_impl(out, Probe::CoverScroll)
}
#[derive(Clone, Copy, PartialEq)]
enum Probe { Table, Removal, ArtistCredits, CoverScroll }

#[path = "cover_scroll_probe.rs"]
mod cover_scroll;

fn run_impl(out: PathBuf, probe: Probe) -> anyhow::Result<()> {
    let removal_only = probe == Probe::Removal;
    fs::create_dir_all(&out)?;
    let profile = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.path());
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
        profile.path().join("profile"),
        None,
    ))?;
    let exec = tokio::runtime::Runtime::new()?;
    exec.block_on(rt.choose_metadata_setup(false))?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.smtc_enabled = false;
        s.watch_library = false;
        if removal_only {
            s.library_folders = vec![profile.path().to_string_lossy().to_string()];
        }
        s.online_lyrics_fallback = false;
        s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
        s.audio_processing.direct_mode = false;
        s.software_volume = 0.;
        s.theme = ThemeMode::Light;
        s.track_activation_mode = twilight_core::TrackActivationMode::DoubleClick;
    })?;
    if probe == Probe::CoverScroll {
        cover_scroll::seed(&rt, profile.path())?;
    } else if probe == Probe::ArtistCredits {
        let music = profile.path().join("Music");
        fs::create_dir(&music)?;
        for (name, bytes) in [
            ("01-duet.flac", include_bytes!("../../../scripts/fixtures/artist-credits/01-duet.flac").as_slice()),
            ("02-solo.flac", include_bytes!("../../../scripts/fixtures/artist-credits/02-solo.flac").as_slice()),
        ] {
            fs::write(music.join(name), bytes)?;
        }
        let scan = twilight_core::LibraryScanner::new(rt.app().db().clone()).scan(&twilight_core::ScanOptions {
            roots: vec![music], mode: twilight_core::ScanMode::Full, ..Default::default()
        })?;
        anyhow::ensure!(scan.errors.is_empty() && scan.tracks_upserted == 2, "scan: {:?}", scan.errors);
    } else {
        seed(&rt, profile.path())?;
    }
    let with_audio = matches!(probe, Probe::Table | Probe::Removal);
    if with_audio {
    let eng = Arc::new(twilight_core::tae::Engine::new()?);
    rt.app().attach_native_engine(eng.clone())?;
    let cfg = twilight_core::tae::OutputConfig {
        output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    eng.set_output_backend(&cfg.output)?;
    eng.set_output_device(&cfg.device_id)?;
    eng.set_output_config(&cfg)?;
    rt.app().playback().apply_output_config(cfg)?;
    }
    let safe = |rt: &TwilightRuntime| -> anyhow::Result<()> {
        let n = rt.app().playback().native().unwrap();
        anyhow::ensure!(
            n.router.committed_config().output.as_str() == "bridge-pcm"
                && n.engine.playback_info()?.output_info.actual_backend == "bridge-pcm"
        );
        Ok(())
    };
    if with_audio { safe(&rt)?; }
    let ret = Arc::new(Mutex::new(None));
    let done = ret.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_quit_mode(gpui::QuitMode::Explicit);cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish(cx);
        cx.spawn(async move|cx|{let job=async{
            let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(900.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);ActiveThemeState::update_global(cx,|t|t.set_mode(ThemeMode::Light,false));v.navigate_to_page("allSongs",cx);v}))})?;
            if probe == Probe::CoverScroll {
                cover_scroll::exercise(h, &out, cx).await?;
                h.update(cx,|_,w,_|w.remove_window())?;return Ok(())
            }
            if probe == Probe::ArtistCredits {
                inspect_artist_credits(h, &out, cx).await?;
                h.update(cx,|_,w,_|w.remove_window())?;return Ok(())
            }
            if removal_only {
                frame(h,cx).await?; file_actions(h,&out,&rt,cx).await?;
                h.update(cx,|_,w,_|w.remove_window())?;return Ok(())
            }
            frame(h,cx).await?;let initial=snap(h,&out,"table",cx)?;anyhow::ensure!(initial["ids"].as_array().unwrap().len()==12);
            pointer(h,1,cx)?;frame(h,cx).await?;key(h,"space",cx)?;frame(h,cx).await?;let one=snap(h,&out,"selection",cx)?;anyhow::ensure!(one["selected"]==json!([[1,2]]),"space: {one}");
            pointer(h,2,cx)?;frame(h,cx).await?;let two=snap(h,&out,"two",cx)?;anyhow::ensure!(two["selected"]==json!([[1,3]]),"click: {two}");
            click(h,"sl-bulk-queue-add",cx)?;frame(h,cx).await?;let queue=rt.app().playback().snapshot().window.unwrap().queue;
            let ids=twilight_db::queue::read_queue_page(rt.app().db(),&queue.id,0,10)?.items.into_iter().map(|it|it.track_id).collect::<Vec<_>>();anyhow::ensure!(ids==["a2","a3"],"{ids:?}");
            anyhow::ensure!(h.update(cx,|v,_,cx|v.local_pages.read(cx).selection.selected_count())?==0,"append left the old selection active");
            click(h,"sl-album-filter",cx)?;frame(h,cx).await?;snap(h,&out,"filters",cx)?;
            // The database-mode text field replaces the in-memory source fixture's select.
            click(h,"album-filter-rate",cx)?;for digit in ["4","4","1","0","0"]{key(h,digit,cx)?;}key(h,"enter",cx)?;frame(h,cx).await?;
            click(h,"sl-album-filter",cx)?;frame(h,cx).await?;let filtered=snap(h,&out,"filtered",cx)?;
            anyhow::ensure!(filtered["ids"]==json!(["a2","a4","a6","a8","a10","a12"]),"rate filter: {filtered}");
            anyhow::ensure!(twilight_db::album_view::AlbumViewState::read_catalog(rt.app().db())?.filters.sample_rate==Some(44100));
            pointer(h,0,cx)?;frame(h,cx).await?;safe(&rt)?;key(h,"enter",cx)?;
            let deadline=Instant::now()+Duration::from_secs(15);let q=loop{frame(h,cx).await?;if let Some(q)=rt.app().playback().snapshot().window && q.queue.total==6 && q.current.as_ref().is_some_and(|i|i.track_id=="a2"){break q.queue} anyhow::ensure!(Instant::now()<deadline,"Enter did not play filtered result");};
            safe(&rt)?;rt.app().playback().pause()?;snap(h,&out,"playing",cx)?;fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({"selectionQueued":ids,"keyboardPlayback":{"queue":q.id,"total":q.total,"current":"a2","index":q.index,"backend":"bridge-pcm"},"savedRate":44100}))?)?;
            click(h,"sl-row-0-title",cx)?;frame(h,cx).await?;
            anyhow::ensure!(h.update(cx,|v,_,cx|{let m=&v.dialogs_host.read(cx).model;m.active_dialog==Some(DialogKind::TrackInfo)&&m.track_editor.track_id=="a2"})?,"title did not open the clicked identity");
            snap(h,&out,"track-info",cx)?;key(h,"escape",cx)?;frame(h,cx).await?;
            click(h,"sl-album-filter",cx)?;frame(h,cx).await?;click(h,"album-filter-reset",cx)?;frame(h,cx).await?;click(h,"sl-album-filter",cx)?;frame(h,cx).await?;
            h.update(cx,|v,w,cx|{v.local_pages.read(cx).table_scroll.scroll_to_item_strict(11,gpui::ScrollStrategy::Bottom);w.refresh();})?;
            frame(h,cx).await?;snap(h,&out,"offscreen",cx)?;click(h,"catalog-locate",cx)?;frame(h,cx).await?;
            let located=h.update(cx,|v,_,cx|{let page=v.local_pages.read(cx);(page.catalog_anchor,page.table_scroll.0.borrow().base_handle.offset().y.as_f32(),page.selection.selected_count())})?;
            anyhow::ensure!(located.0==Some(1)&&located.1.abs()<100.&&located.2==0,"locate altered selection or missed current song: {located:?}");
            anyhow::ensure!(rt.app().playback().snapshot().window.unwrap().queue.id==q.id);snap(h,&out,"located",cx)?;
            pointer(h,1,cx)?;frame(h,cx).await?;key(h,"space",cx)?;frame(h,cx).await?;
            click(h,"sl-bulk-loudness",cx)?;let deadline=Instant::now()+Duration::from_secs(12);
            loop{frame(h,cx).await?;if h.update(cx,|v,_,cx|v.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::LibraryLoudness)&&v.local_pages.read(cx).model.maintenance.loudness_total==1)?{break}anyhow::ensure!(Instant::now()<deadline,"loudness preview selected more than one file");}
            snap(h,&out,"loudness-selection",cx)?;
            key(h,"escape",cx)?;frame(h,cx).await?;click(h,"sl-bulk-tags",cx)?;frame(h,cx).await?;
            anyhow::ensure!(h.update(cx,|v,_,cx|v.local_pages.read(cx).model.maintenance.tag_writer_selected_ids.clone())?==["a2"],"tag writer lost selected identity");
            h.update(cx,|_,w,_|w.remove_window())?;Ok::<_,anyhow::Error>(())}.await;*done.lock().unwrap()=Some(job);cx.update(|cx|cx.quit());}).detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("catalog probe incomplete"))?
}

/// Two independent pointer targets in the same real local row must open different artist pages.
async fn inspect_artist_credits(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let mut results = Vec::new();
    for (index, name, count) in [(0, "蔡依林", 1), (1, "陶喆", 2)] {
        h.update(cx, |v, _, cx| v.navigate_to_page("allSongs", cx))?;
        frame(h, cx).await?;
        let (row, key) = h.update(cx, |v, _, cx| -> anyhow::Result<_> {
            let rows = v.local_pages.read(cx).library_rows.as_ref().ok_or_else(|| anyhow::anyhow!("no library rows"))?;
            let (row, track) = (rows.read)(0..rows.total).map_err(|e|anyhow::anyhow!("{e:?}"))?.into_iter()
                .find(|(_, t)|t.title=="今天你要嫁给我").ok_or_else(||anyhow::anyhow!("duet missing"))?;
            anyhow::ensure!(track.local_artist_links.len()==2 && track.local_artist_links[index].1==name);
            Ok((row,track.local_artist_links[index].0.clone()))
        })??;
        let id = if index==0 {format!("sl-row-{row}-artist")} else {format!("sl-row-{row}-artist-{index}")};
        if index==0 { snap(h,out,"artist-links",cx)?; }
        click(h,&id,cx)?;
        frame(h,cx).await?;
        let receipt = h.update(cx,|v,w,cx| -> anyhow::Result<Value> {
            let pages=v.local_pages.read(cx);
            let a=pages.model.selected_artist.as_ref().ok_or_else(||anyhow::anyhow!("no artist profile after click {id}"))?;
            anyhow::ensure!(v.shell.read(cx).model.active_page_id=="artists" && a.id==key && a.name==name && a.track_count==count,
                "incorrect profile: {:?}", a);
            w.render_to_image()?.save(out.join(format!("gpui-artist-{index}.png")))?;
            Ok(json!({"target":id, "artistKey":a.id, "name":a.name,"trackCount":a.track_count,"page":"artists"}))
        })??;
        results.push(receipt);
    }
    fs::write(out.join("artist-credits-receipt.json"),serde_json::to_vec_pretty(&results)?)?;
    Ok(())
}

async fn file_actions(
    h: H,
    dir: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    use super::library_removal::Surface;
    use twilight_db::music_preferences::exclusions::list_exclusions;
    let recycled = Arc::new(Mutex::new(Vec::new()));
    let record = recycled.clone();
    // This is the only recycler installed in this fixture. Do not call shell APIs.
    h.update(cx, |v, _, _| {
        v.removal.recycle = Some(Arc::new(move |p| {
            let leaf = p.file_name().unwrap().to_string_lossy().to_string();
            record.lock().unwrap().push(leaf.clone());
            if leaf == "a3.wav" {
                Err("文件已被占用".into())
            } else {
                Ok(())
            }
        }))
    })?;
    async fn wait_report(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
        for _ in 0..42 {
            frame(h, cx).await?;
            if h.update(cx, |v, _, _| {
                matches!(v.removal.surface, Some(Surface::Report { .. }))
            })? {
                return Ok(());
            }
        }
        anyhow::bail!("file operation did not report an outcome")
    }
    async fn wait_rows(h: H, total: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
        for _ in 0..30 {
            frame(h, cx).await?;
            if h.update(cx, |v, _, cx| {
                let page = v.local_pages.read(cx);
                page.model.total_library_tracks == total
                    && page.library_rows.as_ref().is_some_and(|s| s.total == total)
                    && cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("sl-row-2")
            })? {
                return Ok(());
            }
        }
        anyhow::bail!("catalog did not settle at {total} rows")
    }
    // Keep the selection bar and both targets above the player on shorter displays.
    async fn show_rows(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
        h.update(cx, |v, w, cx| {
            let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements["sl-row-2"][0];
            let scroll = v.local_pages.read(cx).table_scroll.0.borrow().base_handle.clone();
            let offset = scroll.offset();
            let bottom = w.viewport_size().height.as_f32() - 180.;
            scroll.set_offset(gpui::point(offset.x, offset.y - px((b[1] + b[3] - bottom).max(0.))));
            w.refresh();
        })?;
        frame(h, cx).await
    }
    wait_rows(h, 12, cx).await?;
    show_rows(h, cx).await?;
    click_row(h, 1, gpui::MouseButton::Left, true, cx)?;
    frame(h, cx).await?;
    click_row(h, 2, gpui::MouseButton::Left, true, cx)?;
    frame(h, cx).await?;
    let selected = snap(h, dir, "trash-selection", cx)?;
    anyhow::ensure!(selected["selected"] == json!([[1, 3]]), "selection: {selected}");
    click(h, "sl-bulk-trash", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, _| matches!(
        v.removal.surface,
        Some(Surface::Confirm { files: 2, .. })
    ))?);
    snap(h, dir, "confirm-trash", cx)?;
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        recycled.lock().unwrap().is_empty() && list_exclusions(rt.app().db())?.is_empty()
    );
    click(h, "sl-bulk-trash", cx)?;
    frame(h, cx).await?;
    click(h, "removal-accept", cx)?;
    wait_report(h, cx).await?;
    anyhow::ensure!(h.update(cx,|v,_,_|matches!(&v.removal.surface,Some(Surface::Report{failures,..}) if failures.len()==1))?);
    anyhow::ensure!(
        twilight_db::library::get_track_by_id(rt.app().db(), "a3")?.is_some()
            && twilight_db::library::get_track_by_id(rt.app().db(), "a2")?.is_none()
    );
    wait_rows(h, 11, cx).await?;
    let partial = snap(h, dir, "partial-trash", cx)?;
    anyhow::ensure!(partial["ids"][1] == "a3" && !partial["ids"].as_array().unwrap().contains(&json!("a2")), "partial: {partial}");
    click(h, "removal-cancel", cx)?;
    frame(h, cx).await?;
    // Remove the surviving member from the index only. Its temporary file must remain.
    let remaining = twilight_db::library::get_track_by_id(rt.app().db(), "a3")?
        .unwrap()
        .portable_path;
    show_rows(h, cx).await?;
    click_row(h, 1, gpui::MouseButton::Right, false, cx)?;
    frame(h, cx).await?;
    snap(h, dir, "local-context", cx)?;
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        v.track_context.as_ref().is_some_and(|context| context.clicked.id == "a3")
            && cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("library-context-item-reveal")
    })?, "expected the surviving track's file menu");
    click(h, "library-context-item-remove-from-library", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(twilight_db::library::get_track_by_id(rt.app().db(), "a3")?.is_some());
    snap(h, dir, "confirm-library", cx)?;
    click(h, "removal-accept", cx)?;
    for _ in 0..40 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, _| !v.removal.busy && v.removal.surface.is_none())? {
            break;
        }
    }
    anyhow::ensure!(h.update(cx, |v, _, cx| v.removal.surface.is_none()
        && v.local_pages.read(cx).model.catalog_notice.contains("1 首"))?);
    anyhow::ensure!(Path::new(&remaining).is_file());
    wait_rows(h, 10, cx).await?;
    show_rows(h, cx).await?;
    let removed = snap(h, dir, "library-success", cx)?;
    anyhow::ensure!(removed["ids"] == json!(["a1","a4","a5","a6","a7","a8","a9","a10","a11","a12"]), "library: {removed}");
    click(h, "catalog-tools-trigger", cx)?;
    frame(h, cx).await?;
    click(h, "catalog-tools-已移除", cx)?;
    frame(h, cx).await?;
    let rows = list_exclusions(rt.app().db())?;
    anyhow::ensure!(rows.len() == 2 && rows.iter().all(|r| r.title == "02 · Tide"));
    let source=rows.iter().map(|r|json!({"filePath":r.path,"title":r.title,"artist":r.artist,"excludedAt":chrono::DateTime::from_timestamp_millis(r.created_at).unwrap().to_rfc3339()})).collect::<Vec<_>>();
    fs::write(
        dir.join("removed-source.json"),
        serde_json::to_vec_pretty(&source)?,
    )?;
    snap(h, dir, "removed", cx)?;
    click(h, "removal-clear", cx)?;
    frame(h, cx).await?;
    snap(h, dir, "confirm-clear", cx)?;
    click(h, "removal-cancel", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(list_exclusions(rt.app().db())?.len() == 2);
    click(h, "removal-restore-0", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(
        cx,
        |v, _, _| matches!(&v.removal.surface,Some(Surface::Removed{rows}) if rows.len()==1)
    )?);
    anyhow::ensure!(list_exclusions(rt.app().db())?.len() == 1);

    click(h, "removal-clear", cx)?;
    frame(h, cx).await?;
    click(h, "removal-accept", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(h.update(cx, |v, _, cx| v.removal.surface.is_none()
        && v.local_pages.read(cx).model.catalog_notice.contains("清除"))?);
    anyhow::ensure!(list_exclusions(rt.app().db())?.is_empty() && Path::new(&remaining).is_file());
    fs::write(
        dir.join("removal-readback.json"),
        serde_json::to_vec_pretty(
            &json!({"cancelCalls":0,"recycleBoundary":recycled.lock().unwrap().clone(),"keptAfterRefusal":"a3","recordCounts":[2,2,1,0],"filesKeptOnClear":true,"systemRecyclerInvoked":false}),
        )?,
    )?;
    Ok(())
}
