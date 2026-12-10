//! Local collection navigation through real Search cards and title-bar history.
use super::*;
use std::time::Instant;
#[path = "search_card_probe.rs"] mod card_probe;
#[path = "search_row_probe.rs"] mod row_probe;
#[path = "search_removal_probe.rs"] mod removal_probe;
#[path = "search_playlist_picker_probe.rs"] mod playlist_picker;
#[path = "search_selection_probe.rs"] mod selection_probe;
#[path = "search_metadata_probe.rs"] mod metadata_probe;

fn state(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    Ok(h.update(c,|a,w,cx| {
        let shared=a.shared.lock().unwrap();let s=&shared.streaming;let page=&a.local_pages.read(cx).model;
        let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
        json!({"page":a.shell.read(cx).model.active_page_id,"query":s.search_query,"source":s.search_source_filter,"kind":format!("{:?}",s.search_kind),"loading":s.search_loading,"busy":s.search_status.busy,"error":s.search_error,"offset":s.search_status.offset,"total":s.search_total,"cards":s.search_status.collections.iter().map(|v|json!({"key":v.key,"title":v.title,"count":v.count})).collect::<Vec<_>>(),"detailSection":format!("{:?}",page.detail_section),"detailTitle":page.selected_album.as_ref().map(|v|v.title.clone()).or_else(||page.selected_artist.as_ref().map(|v|v.name.clone())),"rows":a.local_pages.read(cx).library_rows.as_ref().map(|v|v.total),"history":a.history_back.len(),"forward":a.history_forward.len(),"scale":w.scale_factor(),"motion":audit.values.get("main-route-motion").and_then(|v|serde_json::from_str::<Value>(v).ok())})
    })?)
}
async fn ready(
    h: H,
    c: &mut AsyncApp,
    label: &str,
    p: impl Fn(&Value) -> bool,
) -> anyhow::Result<()> {
    for _ in 0..120 {
        draw(h, c)?;
        if p(&state(h, c)?) {
            return Ok(());
        }
        settle(c, 50).await;
    }
    anyhow::bail!("{label}: {}", state(h, c)?)
}
fn screenshot(h: H, c: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<Value> {
    draw(h, c)?;
    let mut s = state(h, c)?;
    let (marks, styles) = h.update(c, |_, w, cx| {
        let marks = cx.global::<twilight_ui::audit::NativeUiAudit>().elements.iter()
            .filter(|(id, _)| id.starts_with("artist-") || id.starts_with("album-"))
            .map(|(id, value)| (id.clone(), json!(value)))
            .collect::<serde_json::Map<_, _>>();
        let prefix = format!("window:{:?}:", w.window_handle().window_id());
        let styles = cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let styles = styles.iter().filter_map(|(id, value)| {
            let id = id.strip_prefix(&prefix)?;
            (id.starts_with("artist-") || id == "#local-artist-title")
                .then(|| (id.to_owned(), json!({"properties":value.properties,"fontPx":value.font_px})))
        }).collect::<serde_json::Map<_, _>>();
        (marks, styles)
    })?;
    s["albumBounds"] = marks.iter().filter(|(id, _)| id.starts_with("album-"))
        .map(|(id, value)| (id.clone(), value.clone())).collect::<serde_json::Map<_, _>>().into();
    s["artistBounds"] = marks.into_iter().filter(|(id, _)| id.starts_with("artist-"))
        .collect::<serde_json::Map<_, _>>().into();
    s["artistStyles"] = styles.into();
    c.update_window(h.into(), |_, w, _| {
        w.render_to_image()?
            .save(out.join(format!("{name}.png")))
            .map_err(anyhow::Error::from)
    })??;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&s)?,
    )?;
    Ok(s)
}
async fn frames(
    h: H,
    c: &mut AsyncApp,
    out: &Path,
    name: &str,
    target: &str,
    back: bool,
) -> anyhow::Result<()> {
    let start = Instant::now();
    let mut captures = vec![];
    while start.elapsed() < Duration::from_millis(850) {
        draw(h, c)?;
        let mut s = state(h, c)?;
        s["elapsedMs"] = (start.elapsed().as_secs_f64() * 1000.).into();
        let image = c.update_window(h.into(), |_, w, _| w.render_to_image())??;
        captures.push((s, image));
        settle(c, 12).await;
    }
    let mut records = vec![];
    for (i, (mut s, image)) in captures.into_iter().enumerate() {
        let file = format!("{name}-{i:02}.png");
        image.save(out.join(&file))?;
        s["file"] = file.into();
        records.push(s);
    }
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&records)?,
    )?;
    let last = records.last().unwrap();
    anyhow::ensure!(
        last["page"] == target && last["motion"]["moving"] == false,
        "{name} destination: {last}"
    );
    let direction = if back { "Some(Back)" } else { "Some(Forward)" };
    anyhow::ensure!(
        last["motion"]["direction"] == direction,
        "{name} direction: {last}"
    );
    let sign = if back { -1. } else { 1. };
    anyhow::ensure!(
        records.iter().any(|s| s["page"] == target
            && s["motion"]["in"][0]
                .as_f64()
                .is_some_and(|n| n * sign > 0.05)
            && s["motion"]["in"][2]
                .as_f64()
                .is_some_and(|n| n > 0.01 && n < 0.99)),
        "{name}: no live horizontal intermediate frame"
    );
    if name.starts_with("album-") && name.ends_with("back") {
        let leaving = records.iter().filter(|s| s["motion"]["out"].is_array()).collect::<Vec<_>>();
        anyhow::ensure!(!leaving.is_empty() && leaving.iter().all(|s|
            s["motion"]["outPresentation"] == "album-unmounted"
                && s["motion"]["outProjection"]["metadataUnmounted"] == true
                && s["motion"]["outProjection"]["inputIsolationVerified"] == true),
            "{name}: album departed with its mounted metadata: {leaving:?}");
    }
    Ok(())
}
async fn query(h: H, c: &mut AsyncApp, value: &str) -> anyhow::Result<()> {
    pointer(h, "native-search-input", true, c)?;
    key(h, "ctrl-a", c)?;
    c.update_window(h.into(), |_, w, cx| {
        let mut k = Keystroke::parse("a")?;
        k.key_char = Some(value.into());
        w.dispatch_keystroke(k, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    ready(h, c, "search completed", |s| {
        s["query"] == value && s["loading"] == false && s["total"] == 1
    })
    .await
}

fn history_forward(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(520.), px(450.)), ..Default::default()
        }), cx);
        w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Navigate(NavigationDirection::Forward),
            position: point(px(520.), px(450.)), click_count: 1, ..Default::default()
        }), cx);
    })?;
    Ok(())
}

async fn reverse_album_return(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    history_forward(h, c)?;
    ready(h, c, "history restores album", |s| s["page"] == "albums"
        && s["rows"] == 5 && s["motion"]["moving"] == false).await?;
    let before = screenshot(h, c, out, "album-forward-restored")?;
    pointer(h, "tb-back", true, c)?;
    let start = Instant::now();
    let leaving = loop {
        draw(h, c)?;
        let s = state(h, c)?;
        if s["page"] == "search" && s["motion"]["out"][2].as_f64().is_some_and(|a| a > 0.01 && a < 0.99) {
            break s;
        }
        anyhow::ensure!(start.elapsed() < Duration::from_millis(900), "album reversal missed departure: {s}");
        settle(c, 8).await;
    };
    history_forward(h, c)?;
    frames(h, c, out, "album-reverse", "albums", false).await?;
    let restored = screenshot(h, c, out, "album-reverse-restored")?;
    desktop_snap(h, c, out, "album-reverse-restored").await?;
    for key in ["detailSection", "detailTitle", "rows"] {
        anyhow::ensure!(restored[key] == before[key], "album reversal lost {key}: {restored}");
    }
    fs::write(out.join("album-reversal.json"), serde_json::to_vec_pretty(&json!({"before":before,"leaving":leaving,"restored":restored}))?)?;
    pointer(h, "tb-back", true, c)?;
    ready(h, c, "search restored after reversal", |s| s["page"] == "search"
        && s["motion"]["moving"] == false).await
}

async fn scroll_album_return(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    history_forward(h, c)?;
    ready(h, c, "album ready before scrolling", |s| s["page"] == "albums"
        && s["rows"] == 5 && s["motion"]["moving"] == false).await?;
    h.update(c, |a, w, cx| {
        let bounds = a.local_pages.read(cx).table_scroll.0.borrow().base_handle.bounds();
        w.dispatch_event(PlatformInput::Scroll(ScrollEvent {
            position: bounds.center(), delta: ScrollDelta::Pixels(point(px(0.), px(-360.))),
            ..Default::default()
        }), cx);
    })?;
    settle(c, 120).await;
    draw(h, c)?;
    let scroll = h.update(c, |a, _, cx| a.local_pages.read(cx).table_scroll.0.borrow().base_handle.offset().y.as_f32())?;
    anyhow::ensure!(scroll < -100., "album wheel did not scroll: {scroll}");
    let mut before = screenshot(h, c, out, "album-scrolled")?;
    before["scrollY"] = json!(scroll);
    fs::write(out.join("album-scrolled.json"), serde_json::to_vec_pretty(&before)?)?;
    desktop_snap(h, c, out, "album-scrolled").await?;
    pointer(h, "tb-back", true, c)?;
    frames(h, c, out, "album-scrolled-back", "search", true).await
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = out.join("profile");
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
    }
    let io = tokio::runtime::Runtime::new()?;
    let picker_mode=std::env::var_os("TWILIGHT_GPUI_SEARCH_PLAYLIST_PROBE").is_some();
    let rt = super::super::builtins_probe::init_with(
        &profile,
        if std::env::var_os("TWILIGHT_GPUI_SEARCH_DARK").is_some() {
            twilight_theme::ThemeMode::Dark
        } else {
            twilight_theme::ThemeMode::Light
        },
        false,
        &io,
        |cfg| if picker_mode {playlist_picker::configure(cfg,&profile,&io)} else {Ok(())},
    )?;
    if picker_mode {io.block_on(playlist_picker::seed(&rt,&profile))?;}
    let metadata_mode = std::env::var_os("TWILIGHT_GPUI_SEARCH_METADATA_PROBE").is_some();
    let recent_credits = std::env::var_os("TWILIGHT_GPUI_RECENT_CREDIT_PROBE").is_some();
    if metadata_mode || recent_credits { io.block_on(metadata_probe::seed(&rt,&profile))?; }
    if recent_credits {
        io.block_on(rt.plugin_manager().ensure_plugin_active("com.example.search-credit"))?;
        metadata_probe::seed_recent(&rt)?;
    }
    let removal_mode=std::env::var_os("TWILIGHT_GPUI_SEARCH_REMOVAL_PROBE").is_some();
    if removal_mode { io.block_on(removal_probe::seed(&rt,&profile))?; }
    let selection_mode = std::env::var_os("TWILIGHT_GPUI_SEARCH_SELECTION_PROBE").is_some();
    if selection_mode {selection_probe::seed(&rt,&profile)?;}
    rt.app().update_settings(|s| {
        s.motion_preference = twilight_core::MotionPreference::Full;
        s.player_bar = Some(json!({"mode":"compact","modeSource":"user","visibility":"visible"}));
    })?;
    let ret = Arc::new(Mutex::new(None));
    let result = ret.clone();
    let shutdown = rt.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
        SessionContext::new(Some(rt),None,Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move|c|{let job=async{
            let h=c.update(|cx|{let mut opt=main_window_options(cx);opt.show=false;opt.focus=false;cx.open_window_sync(opt,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
            h.update(c,|_,w,_|crate::capture::present_motion_fixture(w,1100.,720.))??;
            super::super::navigation_motion_probe::resize(h,1100.,720.,c).await?;settle(c,450).await;draw(h,c)?;
            if rect(h,"nav-item-search",c).is_err(){pointer(h,"tb-menu",true,c)?;settle(c,320).await;}
            pointer(h,"nav-item-search",true,c)?;ready(h,c,"search route",|s|s["page"]=="search").await?;settle(c,350).await;
            if h.update(c,|a,_,cx|a.shell.read(cx).model.menu_open)? {pointer(h,"tb-menu",true,c)?;settle(c,300).await;}
            if removal_mode { return removal_probe::run(h,c,&out).await; }
            if recent_credits { return metadata_probe::run_recent(h,c,&out).await; }
            if metadata_mode { return metadata_probe::run(h,c,&out).await; }
            if std::env::var_os("TWILIGHT_GPUI_CATALOG_POINTER_PROBE").is_some() {return metadata_probe::catalog_pointer(h,c,&out).await;}
            pointer(h,"search-source-trigger",true,c)?;settle(c,120).await;pointer(h,"search-source-opt-1",true,c)?;
            if std::env::var_os("TWILIGHT_GPUI_SEARCH_ROW_PROBE").is_some() {
                row_probe::run(h,c,&out).await?;
                return Ok::<_,anyhow::Error>(());
            }
            if picker_mode {return playlist_picker::run(h,c,&out).await;}
            if selection_mode {return selection_probe::run(h,c,&out).await;}
            pointer(h,"native-search-kind-Albums",true,c)?;settle(c,120).await;query(h,c,"Glass").await?;
            if std::env::var_os("TWILIGHT_GPUI_SEARCH_CARD_PROBE").is_some() { card_probe::arrival(h,c,&out).await?; }
            settle(c,300).await;
            let albums=screenshot(h,c,&out,"album-query")?;
            if std::env::var_os("TWILIGHT_GPUI_SEARCH_CARD_PROBE").is_some() {
                card_probe::run(h,c,&out).await?;
                return Ok::<_,anyhow::Error>(());
            }
            pointer(h,"search-collection-0",true,c)?;frames(h,c,&out,"album-enter","albums",false).await?;
            ready(h,c,"album detail",|s|s["detailSection"]=="AlbumDetail"&&s["rows"]==5).await?;screenshot(h,c,&out,"album-detail")?;desktop_snap(h,c,&out,"album-detail").await?;
            pointer(h,"tb-back",true,c)?;frames(h,c,&out,"album-back","search",true).await?;
            let restored=screenshot(h,c,&out,"album-return")?;
            for key in ["query","source","kind","offset","total","cards"]{anyhow::ensure!(restored[key]==albums[key],"album return lost {key}: {restored}");}
            reverse_album_return(h,c,&out).await?;
            scroll_album_return(h,c,&out).await?;
            let restored=state(h,c)?;
            for key in ["query","source","kind","offset","total","cards"]{anyhow::ensure!(restored[key]==albums[key],"album reversal return lost {key}: {restored}");}
            pointer(h,"native-search-kind-Artists",true,c)?;settle(c,120).await;query(h,c,"Mira").await?;settle(c,300).await;
            let artists=screenshot(h,c,&out,"artist-query")?;
            pointer(h,"search-collection-0",true,c)?;frames(h,c,&out,"artist-enter","artists",false).await?;
            ready(h,c,"artist detail",|s|matches!(s["detailSection"].as_str(),Some("ArtistDetail"|"ArtistIdentity"))&&s["rows"]==5).await?;
            let detail=screenshot(h,c,&out,"artist-detail")?;
            desktop_snap(h,c,&out,"artist-detail").await?;
            let portrait=&detail["artistBounds"]["artist-portrait"][0];
            let title=&detail["artistBounds"]["artist-title"][0];
            anyhow::ensure!(portrait[0].as_f64().unwrap_or_default()>title[0].as_f64().unwrap_or(f64::MAX)+300.
                && portrait[3].as_f64().unwrap_or_default()>250.
                && detail["artistStyles"]["#local-artist-title"]["fontPx"].as_f64().is_some_and(|v|v>40.),
                "built-in artist detail lost its source CSS layout: {detail}");
            pointer(h,"tb-back",true,c)?;frames(h,c,&out,"artist-back","search",true).await?;
            let restored=screenshot(h,c,&out,"artist-return")?;
            for key in ["query","source","kind","offset","total","cards"]{anyhow::ensure!(restored[key]==artists[key],"artist return lost {key}: {restored}");}
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"albumMembers":5,"artistMembers":5,"restoredQueryKindSourcePageAndCards":true,"forwardAndBackHorizontalFrames":true,"albumDepartureReversalRestoresDetail":true,"builtInArtistHeroLayout":true}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;if let Err(e)=&job{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));}*result.lock().unwrap()=Some(job);c.update(|cx|cx.quit());}).detach();
    });
    io.block_on(shutdown.shutdown_async())?;
    ret.lock().unwrap().take().unwrap()
}
