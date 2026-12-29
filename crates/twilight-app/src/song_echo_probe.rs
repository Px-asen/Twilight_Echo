//! Echo song list: the default preset's all-songs page on the seeded Echo library, captured at
//! rest and through hover, playback, selection, the tools menu, search, an empty search and a
//! scroll. `songs-motion` samples the entrance; `songs-sync` changes tracks during a search.
use super::*;
use gpui::{PlatformInput, ScrollDelta, ScrollEvent};
use twilight_pages::local_pages::LocalPagesAction;
#[path = "library_echo_probe.rs"]
mod library;

fn shoot(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let (state, pixels) = capture_frame(h, out, name, cx)?;
    pixels.save(out.join(format!("{name}.png")))?;
    Ok(state)
}

fn capture_frame(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<(Value, image::RgbaImage)> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        window.refresh();
        window.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    h.update(cx, |v, w, cx| {
        hidden(w)?;
        let page = v.local_pages.read(cx);
        let controls = cx.global::<twilight_ui::audit::NativeUiAudit>().elements.clone();
        let ours = controls
            .iter()
            .filter(|(k, _)| ["sl-", "catalog-", "collection-", "search-", "native-search-"]
                .iter().any(|prefix| k.starts_with(prefix)))
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect::<serde_json::Map<_, _>>();
        let state = json!({
            "count": page.model.total_library_tracks,
            "query": page.model.search_query,
            "selected": page.selection.selected_ranges,
            "current": page.model.active_track_id,
            "playing": page.model.playback.is_playing,
            "controls": ours,
            "viewport": [w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()],
        });
        fs::write(out.join(format!("{name}.json")), serde_json::to_vec_pretty(&state)?)?;
        Ok((state, w.render_to_image()?))
    })?
}

fn pointer(h: H, x: f32, y: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: gpui::point(px(x), px(y)), ..Default::default() }), cx);
        Ok::<_, anyhow::Error>(())
    })?
}

async fn frames(h: H, n: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..n {
        frame(h, cx).await?;
    }
    Ok(())
}

async fn scroll(h: H, dy: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: gpui::point(px(640.), px(400.)),
                delta: ScrollDelta::Pixels(gpui::point(px(0.), px(dy))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    pointer(h, 6., 360., cx)?;
    frames(h, 3, cx).await
}

/// Centre of the `index`th recorded bounds for `id`, if it is inside the viewport.
fn centre(state: &Value, id: &str, index: usize) -> Option<(f32, f32)> {
    let b = state["controls"][id].as_array()?.get(index)?.as_array()?;
    let v: Vec<f32> = b.iter().filter_map(|n| n.as_f64().map(|n| n as f32)).collect();
    let (x, y) = (v[0] + v[2] / 2., v[1] + v[3] / 2.);
    let vp = state["viewport"].as_array()?;
    (y > 40. && y < vp[1].as_f64()? as f32 - 80. && v[2] > 0.).then_some((x, y))
}

/// The sleeve follows the variable number of wall tiles, just before the text column.
fn sleeve_centre(state: &Value) -> Option<(f32, f32)> {
    let stage = state["controls"]["sl-echo-stage"].as_array()?;
    centre(state, "sl-echo-stage", stage.len().checked_sub(2)?)
}

/// The left edge of a row, where a click selects rather than plays.
fn row_edge(state: &Value, display: usize) -> Option<(f32, f32)> {
    let b = state["controls"][format!("sl-row-{display}")].as_array()?.first()?.as_array()?;
    let v: Vec<f32> = b.iter().filter_map(|n| n.as_f64().map(|n| n as f32)).collect();
    Some((v[0] + 6., v[1] + v[3] / 2.))
}

fn click_at(h: H, at: (f32, f32), cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let position = gpui::point(px(at.0), px(at.1));
        w.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position, ..Default::default() }), cx);
        w.dispatch_event(
            PlatformInput::MouseDown(gpui::MouseDownEvent { position, button: gpui::MouseButton::Left, click_count: 1, ..Default::default() }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(gpui::MouseUpEvent { position, button: gpui::MouseButton::Left, click_count: 1, ..Default::default() }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })?
}

async fn hover_shot(h: H, out: &Path, name: &str, at: (f32, f32), cx: &mut AsyncApp) -> anyhow::Result<Value> {
    pointer(h, at.0, at.1, cx)?;
    frames(h, 3, cx).await?;
    let state = shoot(h, out, name, cx)?;
    pointer(h, 6., 360., cx)?;
    frame(h, cx).await?;
    Ok(state)
}

fn send(h: H, action: LocalPagesAction, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let bus = h.update(cx, |v, _, cx| v.local_pages.read(cx).actions.clone())?;
    bus.dispatch(&action);
    Ok(())
}

async fn rows_ready(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..80 {
        frame(h, cx).await?;
        let ready = cx.update(|cx| cx.global::<twilight_ui::audit::NativeUiAudit>().elements.contains_key("sl-row-0"));
        if ready {
            return Ok(());
        }
    }
    anyhow::bail!("song rows never arrived")
}

async fn playback_sync(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    send(h, LocalPagesAction::SetSearchQuery("rain".into()), cx)?;
    frames(h, 8, cx).await?;
    let mut sleeve = None;
    for (control, id, playing) in [
        ("loaded", "a12", false),
        ("pb-play-pause", "a12", true),
        ("pb-next", "a1", true),
        ("sleeve", "a1", false),
    ] {
        match control {
            "loaded" => (),
            "sleeve" => click_at(h, sleeve.ok_or_else(|| anyhow::anyhow!("missing sleeve"))?, cx)?,
            _ => super::super::live_route_probe::press(h, control, false, cx).await?,
        }
        pointer(h, 6., 360., cx)?;
        frame(h, cx).await?;
        let state = shoot(h, out, &format!("sync-{control}"), cx)?;
        sleeve = sleeve_centre(&state);
        h.update(cx, |v, _, cx| {
            let page = v.local_pages.read(cx);
            let m = &page.model;
            let bar = &v.shell.read(cx).model.playback;
            let hero = m.featured_track().ok_or_else(|| anyhow::anyhow!("missing song list track"))?;
            let results = page.library_rows.as_ref().map(|r| r.total);
            anyhow::ensure!(m.search_query == "rain" && results == Some(4),
                "search changed after {control}: {:?}, {results:?} results", m.search_query);
            anyhow::ensure!(
                bar.track_id.as_deref() == Some(id) && bar.is_playing == playing,
                "{control} left the bar on {:?}, playing={}", bar.track_id, bar.is_playing
            );
            anyhow::ensure!(
                hero.id == id && hero.title == bar.title && hero.artist == bar.artist && hero.cover_url == bar.cover_url
                    && m.active_track_id == bar.track_id && m.playback.is_playing == playing,
                "song list shows {} after {control}, expected {id}", hero.id
            );
            Ok::<_, anyhow::Error>(())
        })??;
    }
    Ok(())
}

pub(super) fn run(out: PathBuf, stage: &str) -> anyhow::Result<()> {
    // The desktop executable links a 32 MiB main stack; examples get the 1 MiB default, which
    // unoptimised builds of the song list exceed.
    let stage = stage.to_owned();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || capture(out, &stage))?
        .join()
        .map_err(|_| anyhow::anyhow!("songs capture panicked"))?
}

fn capture(out: PathBuf, stage: &str) -> anyhow::Result<()> {
    let shelves = stage.starts_with("shelves-");
    let search_only = stage.starts_with("shelves-search-");
    let sync = stage == "songs-sync";
    let wide = stage == "shelves-search-wide";
    let dark = stage.ends_with("-dark");
    let motion = stage.ends_with("-motion");
    let narrow = stage.ends_with("-narrow");
    let size = if narrow {
        (if shelves { 544. } else { 820. }, 760.)
    } else if wide {
        (1496., 855.)
    } else {
        (1264., 727.)
    };
    fs::create_dir_all(&out)?;
    let dir = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", dir.path());
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        if motion {
            std::env::remove_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS");
        } else {
            std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        }
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE);
    }
    let io = tokio::runtime::Runtime::new()?;
    let tone = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    let rt = super::super::builtins_probe::init(dir.path(), tone, false, &io)?;
    super::echo_probe::seed(&rt)?;
    if sync {
        super::echo_probe::seed_playback_sync(&rt, dir.path())?;
    }
    let tag = stage.trim_start_matches("songs-").to_string();
    let ret = Arc::new(Mutex::new(None));
    let done = ret.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default()).publish(cx);
        cx.spawn(async move |cx| {
            let job = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.window_min_size = Some(gpui::size(px(470.), px(500.)));
                    o.show = false;
                    o.focus = false;
                    o.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        gpui::size(px(size.0), px(size.1)),
                    )));
                    cx.open_window_sync(o, |w, cx| {
                        cx.new(|cx| {
                            let mut v = TwilightDesktopApp::new(None, w, cx);
                            let page = if search_only { "search" } else if shelves { "folders" } else { "allSongs" };
                            v.navigate_to_page(page, cx);
                            v
                        })
                    })
                })?;
                if shelves {
                    if narrow || wide { super::super::navigation_motion_probe::resize(h, size.0, size.1, cx).await?; }
                    if search_only && !narrow {
                        h.update(cx, |v, _, cx| {
                            v.shell.update(cx, |s, cx| {
                                s.model.menu_open = true;
                                s.model.expanded_groups = vec!["local-library".into()];
                                cx.notify();
                            });
                        })?;
                    }
                    return library::exercise(h, &out, motion, search_only, cx).await;
                }
                if motion {
                    for i in 0..10 {
                        cx.update_window(h.into(), |_, w, cx| {
                            hidden(w)?;
                            w.refresh();
                            w.draw(cx).clear(cx);
                            Ok::<_, anyhow::Error>(())
                        })??;
                        shoot(h, &out, &format!("{tag}-{i}"), cx)?;
                        cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
                    }
                    return Ok(());
                }
                frame(h, cx).await?;
                if narrow {
                    super::super::navigation_motion_probe::resize(h, size.0, size.1, cx).await?;
                }
                rows_ready(h, cx).await?;
                pointer(h, 6., 360., cx)?;
                if sync {
                    return playback_sync(h, &out, cx).await;
                }
                frames(h, 2, cx).await?;
                let first = shoot(h, &out, &format!("{tag}-0"), cx)?;
                for id in ["sl-play-all", "sl-shuffle-all", "catalog-search-input", "catalog-tools-trigger", "sl-row-0"] {
                    anyhow::ensure!(first["controls"].get(id).is_some(), "missing {id}: {first}");
                }
                if tag.starts_with("focus-") {
                    let at = centre(&first, "catalog-search-input", 0)
                        .ok_or_else(|| anyhow::anyhow!("search input outside the viewport"))?;
                    click_at(h, at, cx)?;
                    frames(h, 3, cx).await?;
                    shoot(h, &out, &format!("{tag}-focused"), cx)?;
                    let focus = cx.update(|cx| cx.global::<twilight_ui::audit::NativeUiAudit>()
                        .values.get("native-input-focus:sl-search").cloned().unwrap_or_default());
                    anyhow::ensure!(serde_json::from_str::<Value>(&focus)?["focused"] == true, "search did not focus");
                    return Ok(());
                }
                if let Some(at) = centre(&first, "sl-row-1", 0) {
                    hover_shot(h, &out, &format!("{tag}-0-row"), at, cx).await?;
                }
                if let Some(at) = sleeve_centre(&first) {
                    hover_shot(h, &out, &format!("{tag}-0-sleeve"), at, cx).await?;
                }
                if let Some(at) = centre(&first, "sl-play-all", 0) {
                    hover_shot(h, &out, &format!("{tag}-0-play"), at, cx).await?;
                }

                // Playing: the record turns, the row lights up and its progress runs.
                super::super::live_route_probe::press(h, "sl-play-all", false, cx).await?;
                pointer(h, 6., 360., cx)?;
                frames(h, 4, cx).await?;
                let playing = shoot(h, &out, &format!("{tag}-1-playing"), cx)?;
                if let Some(at) = centre(&playing, "sl-row-0", 0) {
                    hover_shot(h, &out, &format!("{tag}-1-current"), at, cx).await?;
                }
                rt.app().playback().pause()?;
                frames(h, 3, cx).await?;
                shoot(h, &out, &format!("{tag}-1-paused"), cx)?;

                // Selection: focus a row, toggle it with space, then add another with a click.
                if let Some(at) = row_edge(&playing, 0) {
                    click_at(h, at, cx)?;
                    frame(h, cx).await?;
                    key(h, "space", cx)?;
                    frames(h, 2, cx).await?;
                }
                shoot(h, &out, &format!("{tag}-2-one"), cx)?;
                let second = h.update(cx, |v, _, cx| v.local_pages.read(cx).model.tracks.get(1).map(|t| t.id.clone()))?;
                if let Some(id) = second {
                    send(h, LocalPagesAction::CatalogRow { id, index: 1, gesture: twilight_pages::local_pages::catalog_table::Gesture::Toggle }, cx)?;
                }
                pointer(h, 6., 360., cx)?;
                frames(h, 4, cx).await?;
                let selected = shoot(h, &out, &format!("{tag}-2-selection"), cx)?;
                anyhow::ensure!(selected["controls"].get("sl-bulk-toolbar").is_some(), "selection bar missing: {selected}");
                super::super::live_route_probe::press(h, "sl-bulk-clear", false, cx).await?;
                pointer(h, 6., 360., cx)?;
                frames(h, 3, cx).await?;

                // The library tools.
                super::super::live_route_probe::press(h, "catalog-tools-trigger", false, cx).await?;
                frames(h, 4, cx).await?;
                let tools = shoot(h, &out, &format!("{tag}-3-tools"), cx)?;
                if let Some(at) = centre(&tools, "catalog-tools-重复检查", 0) {
                    hover_shot(h, &out, &format!("{tag}-3-tools-hover"), at, cx).await?;
                }
                super::super::live_route_probe::press(h, "catalog-tools-trigger", false, cx).await?;
                frames(h, 3, cx).await?;

                // Search, then a search with no results.
                send(h, LocalPagesAction::SetSearchQuery("rain".into()), cx)?;
                frames(h, 8, cx).await?;
                shoot(h, &out, &format!("{tag}-4-search"), cx)?;
                send(h, LocalPagesAction::SetSearchQuery("没有这首歌".into()), cx)?;
                frames(h, 8, cx).await?;
                shoot(h, &out, &format!("{tag}-4-empty"), cx)?;
                send(h, LocalPagesAction::SetSearchQuery(String::new()), cx)?;
                frames(h, 8, cx).await?;

                for i in 5..=6 {
                    scroll(h, -360., cx).await?;
                    shoot(h, &out, &format!("{tag}-{i}"), cx)?;
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(job);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ret.lock().unwrap().take().ok_or_else(|| anyhow::anyhow!("incomplete songs capture"))?
}
