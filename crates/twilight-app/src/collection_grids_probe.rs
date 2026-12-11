//! Hidden production collection routes, native key/mouse events, and SQLite readback.
use super::lyrics_settings_probe::{click, hidden};
use super::*;
#[path="collection_history_probe.rs"] mod history;
#[path="collection_covers_probe.rs"] mod covers;
use gpui::{AsyncApp, KeyUpEvent, PlatformInput};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};
use twilight_core::twilight_db::{
    self,
    collection_view::{Kind, Sort, State},
    library::{TrackInput, upsert_tracks},
};
type H = WindowHandle<TwilightDesktopApp>;
async fn frame(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..5 {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| a.elements.clear());
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
    Ok(())
}

fn key(h: H, k: &'static str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let k = gpui::Keystroke::parse(k)?;
        w.dispatch_keystroke(k.clone(), cx);
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: k }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx,|v,_,cx|{let p=v.local_pages.read(cx);json!({"grid":p.model.collection_grid,"album":p.model.selected_album,"artist":p.model.selected_artist,"scroll":p.grid_scroll.0.borrow().base_handle.offset().y.as_f32(),"route":p.model.route,"section":p.model.detail_section})}).map_err(Into::into)
}
async fn focus_card(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..100 {
        key(h, "tab", cx)?;
        frame(h, cx).await?;
        if cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key(&format!("collection-focused:{id}"))
        }) {
            return Ok(());
        }
    }
    anyhow::bail!("Tab did not reach collection {id}")
}
async fn ready(h: H, kind: Kind, total: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let read_grid = |cx: &mut AsyncApp| {
        h.update(cx, |v, _, cx| {
            v.local_pages.read(cx).model.collection_grid.as_ref().map(|grid| {
                let count = match grid.kind {
                    Kind::Albums => grid.albums.len(),
                    Kind::Artists => grid.artists.len(),
                };
                (grid.kind, count, grid.loading, grid.error.clone(), grid.state.clone())
            })
        })
    };
    for _ in 0..35 {
        frame(h, cx).await?;
        if let Some((actual, count, false, error, _)) = read_grid(cx)?
            && actual == kind
        {
            anyhow::ensure!(error.is_none(), "collection query failed: {error:?}");
            if count == total {
                // Data may settle after the last draw. Let the following frames
                // consume layout measurements and asynchronous image readiness.
                frame(h, cx).await?;
                return Ok(());
            }
        }
    }
    anyhow::bail!(
        "expected {total} {kind:?}; got {:?} (kind, count, loading, error, filters)",
        read_grid(cx)?
    )
}
fn snapshot(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let s = state(h, cx)?;
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;
        let cover_state=s["grid"]["albums"].as_array().and_then(|a|a.first()).and_then(|a|a["cover_url"].as_str()).map(|src|match twilight_ui::resolve_image_source(src){gpui::ImageSource::Resource(resource)=>match w.get_asset::<gpui::ImgResourceLoader>(&resource,cx){Some(Ok(_))=>"loaded".into(),Some(Err(e))=>format!("error {e}"),None=>"pending".into()},_=>"inline".into()});
        let audit=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let cards=audit.iter().filter(|(k,_)|k.starts_with("collection-card-")).collect::<BTreeMap<_,_>>();
        anyhow::ensure!(cards.len()<100,"grid rendered {} cards",cards.len());
        w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;
        fs::write(out.join(format!("gpui-{name}.json")),serde_json::to_vec_pretty(&json!({"state":s,"cards":cards,"elements":audit,"coverState":cover_state,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"hidden":true}))?)?;
        Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
fn seed(rt: &TwilightRuntime, out: &Path) -> anyhow::Result<()> {
    let mut rows = Vec::new();
    let mut source = Vec::new();
    let cover = out.join("cover.png");
    let mut png = image::RgbaImage::new(240, 240);
    for (x, y, p) in png.enumerate_pixels_mut() {
        *p = image::Rgba([
            32 + (x / 4) as u8,
            72 + (y / 3) as u8,
            112 + ((x + y) / 8) as u8,
            255,
        ]);
    }
    png.save(&cover)?;
    let cover = cover.canonicalize()?.to_string_lossy().into_owned();
    for i in 0..416 {
        let letter = (b'A' + (i / 16) as u8) as char;
        let title =
            format!("{letter} collection {i:03} — Complete recordings and concert sessions");
        let artist = format!("{letter} Ensemble {i:03}");
        let genre = if i % 2 == 0 { "Jazz;Acoustic" } else { "Rock" };
        let id = format!("collection-{i}");
        let path = format!("D:/CollectionFixture/{i}/{id}.wav");
        rows.push(TrackInput {
            id: id.clone(),
            title: format!("Opening {i:03}"),
            album: title.clone(),
            album_id: Some(format!("album-{i}")),
            artist: artist.clone(),
            genre: genre.into(),
            file_path: path.clone(),
            source: "local".into(),
            duration: 180.,
            added_at: 1000 + i,
            release_date: Some("2024-09-12".into()),
            cover_ref: Some(cover.clone()),
            ..Default::default()
        });
        source.push(json!({"id":id,"title":format!("Opening {i:03}"),"album":title,"albumId":format!("album-{i}"),"artist":artist,"genre":genre,"source":"local","filePath":path,"fileName":format!("{id}.wav"),"duration":180,"addedAt":1000+i,"releaseDate":"2024-09-12","cover":cover}));
    }
    upsert_tracks(rt.app().db(), &rows)?;
    fs::write(
        out.join("fixture.json"),
        serde_json::to_vec_pretty(&source)?,
    )?;
    Ok(())
}
async fn exercise(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    reopen: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    if reopen {
        ready(h, Kind::Albums, 208, cx).await?;
        let s = state(h, cx)?;
        anyhow::ensure!(
            s["grid"]["state"]["sort"] == "added-newest" && s["grid"]["state"]["genre"] == "jazz"
        );
        snapshot(h, out, "reopened", cx)?;
        return Ok(());
    }
    ready(h, Kind::Albums, 416, cx).await?;
    snapshot(h, out, "albums-wide", cx)?;
    click(h, "sl-az-M", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(state(h, cx)?["scroll"].as_f64().unwrap() < -1000.);
    snapshot(h, out, "albums-letter-m", cx)?;
    cx.update(|cx| {
        let bounds =
            cx.global::<twilight_ui::audit::NativeUiAudit>().elements["collection-header"][0];
        anyhow::ensure!(
            bounds[1] + bounds[3] < 40.,
            "collection header stayed fixed while scrolling: {bounds:?}"
        );
        Ok::<_, anyhow::Error>(())
    })?;
    let album = state(h, cx)?["grid"]["albums"][192]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    focus_card(h, &album, cx).await?;
    let before_enter = state(h, cx)?["scroll"].as_f64().unwrap();
    key(h, "enter", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state(h, cx)?["album"]["id"] == album,
        "keyboard failed: {}",
        state(h, cx)?
    );
    snapshot(h, out, "album-enter", cx)?;
    h.update(cx, |v, _, cx| v.navigate_to_page("albums", cx))?;
    ready(h, Kind::Albums, 416, cx).await?;
    let restored = state(h, cx)?["scroll"].as_f64().unwrap();
    anyhow::ensure!((before_enter - restored).abs() <= 2., "album grid offset changed from {before_enter} to {restored}");
    history::scroll(h, -restored as f32 + 1., cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(state(h, cx)?["scroll"].as_f64().unwrap().abs() <= 2.);
    click(h, "collection-genre-input", cx)?;
    for c in ["j", "a", "z", "z"] {
        key(h, c, cx)?;
    }
    ready(h, Kind::Albums, 208, cx).await?;
    snapshot(h, out, "albums-jazz", cx)?;
    click(h, "collection-sort-trigger", cx)?;
    frame(h, cx).await?;
    click(h, "collection-sort-opt-2", cx)?;
    ready(h, Kind::Albums, 208, cx).await?;
    let sorted = state(h, cx)?;
    anyhow::ensure!(sorted["grid"]["albums"][0]["id"] == "id:album-414");
    snapshot(h, out, "albums-added", cx)?;
    h.update(cx, |v, _, cx| v.navigate_to_page("artists", cx))?;
    ready(h, Kind::Artists, 416, cx).await?;
    snapshot(h, out, "artists-wide", cx)?;
    let artist = state(h, cx)?["grid"]["artists"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    focus_card(h, &artist, cx).await?;
    key(h, "space", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(state(h, cx)?["artist"]["id"] == artist);
    snapshot(h, out, "artist-space", cx)?;
    let hwnd = cx.update_window(h.into(), |_, w, _| {
        crate::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { super::settings_navigation_probe::size_hidden(hwnd, 820, 720) })
        .await?;
    h.update(cx, |v, _, cx| v.navigate_to_page("albums", cx))?;
    ready(h, Kind::Albums, 208, cx).await?;
    snapshot(h, out, "albums-narrow", cx)?;
    h.update(cx, |v, _, cx| v.navigate_to_page("artists", cx))?;
    ready(h, Kind::Artists, 416, cx).await?;
    snapshot(h, out, "artists-narrow", cx)?;
    h.update(cx, |v, _, cx| {
        v.handle_local_action(LocalPagesAction::SetCollectionGenre("Rock".into()), cx);
        v.handle_local_action(
            LocalPagesAction::SetCollectionGenre("does-not-exist".into()),
            cx,
        );
    })?;
    ready(h, Kind::Artists, 0, cx).await?;
    snapshot(h, out, "artists-empty", cx)?;
    h.update(cx, |v, _, cx| {
        v.handle_local_action(LocalPagesAction::SetCollectionGenre(String::new()), cx);
        v.navigate_to_page("home", cx);
        v.navigate_to_page("albums", cx);
    })?;
    ready(h, Kind::Albums, 208, cx).await?;
    let album_state = State::read(rt.app().db(), Kind::Albums)?;
    let artist_state = State::read(rt.app().db(), Kind::Artists)?;
    anyhow::ensure!(
        album_state.sort == Sort::AddedNewest
            && album_state.genre.as_deref() == Some("jazz")
            && artist_state == State::default()
    );
    let mut queries = Vec::new();
    for kind in [Kind::Albums, Kind::Artists] {
        for sort in Sort::ALL {
            for genre in ["", "jazz", "Rock", "does-not-exist"] {
                let s = twilight_db::collection_view::query(
                    rt.app().db(),
                    kind,
                    &State {
                        sort,
                        genre: (!genre.is_empty()).then(|| genre.to_owned()),
                    },
                    "",
                    ";",
                )?;
                queries.push(json!({"kind":kind.key(),"sort":sort.key(),"genre":genre,"total":s.items.len(),"names":s.items.iter().map(|i|&i.summary.name).collect::<Vec<_>>(),"counts":s.items.iter().map(|i|i.summary.track_count).collect::<Vec<_>>()}));
            }
        }
    }
    fs::write(
        out.join("query-readback.json"),
        serde_json::to_vec_pretty(&queries)?,
    )?;
    fs::write(
        out.join("readback.json"),
        serde_json::to_vec_pretty(
            &json!({"albums":album_state,"artists":artist_state,"count":rt.app().db().read(|c|Ok(c.query_row("SELECT count(*) FROM tracks",[],|r|r.get::<_,i64>(0))?))?,"keyboard":["album Enter","artist Space"],"hidden":true,"audio":"not opened"}),
        )?,
    )?;
    Ok(())
}
pub fn run_history(out:PathBuf)->anyhow::Result<()>{run_case(out,false,true,None)}
pub fn run_covers(out:PathBuf,dark:bool)->anyhow::Result<()>{run_case(out,false,false,Some(dark))}
pub fn run(out: PathBuf, reopen: bool) -> anyhow::Result<()> {run_case(out,reopen,false,None)}
fn run_case(out: PathBuf, reopen: bool, navigation:bool, cover_tone:Option<bool>) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let out = out.canonicalize()?;
    let profile = if reopen {
        PathBuf::from(fs::read_to_string(out.join("profile-path.txt"))?)
    } else {
        let p = tempfile::tempdir_in(&out)?.keep();
        fs::write(out.join("profile-path.txt"), p.to_string_lossy().as_bytes())?;
        p
    };
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
        &profile, None,
    ))?;
    let io = tokio::runtime::Runtime::new()?;
    io.block_on(rt.choose_metadata_setup(false))?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.watch_library = false;
        s.smtc_enabled = false;
        s.online_lyrics_fallback = false;
        s.window_transparency = false;
        s.theme = if cover_tone==Some(true){ThemeMode::Dark}else{ThemeMode::Light};
    })?;
    if cover_tone.is_some(){covers::seed(&rt)?;}else if !reopen {
        seed(&rt, &out)?;
    }
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default()).publish(cx);
        cx.spawn(async move |cx| {
            let job = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.show = false;
                    o.focus = false;
                    o.window_bounds = Some(WindowBounds::Windowed(Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        size(px(1264.), px(727.)),
                    )));
                    cx.open_window_sync(o, |w, cx| {
                        cx.new(|cx| {
                            let mut v = TwilightDesktopApp::new(None, w, cx);
                            v.navigate_to_page("albums", cx);
                            v.refresh_library(cx);
                            v
                        })
                    })
                })?;
                if cover_tone.is_some(){Box::pin(covers::run(h,&out,cx)).await?;}else if navigation{Box::pin(history::run(h,&out,&rt,cx)).await?;}else{Box::pin(exercise(h,&out,&rt,reopen,cx)).await?;}
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(job);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("incomplete collection run"))?
}
