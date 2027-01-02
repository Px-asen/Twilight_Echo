//! Echo home: isolated library, seeded flat covers and a month of listening, captured top to
//! bottom with hover states. `echo-motion` keeps real-time animation on and samples the entrance;
//! `echo-marquee` hovers names too long for their column and follows them as they roll.
use super::*;
use gpui::{PlatformInput, ScrollDelta, ScrollEvent};
use twilight_core::twilight_db::library;

/// Flat abstract jackets with one clear dominant hue each.
fn jacket(path: &Path, style: u8) -> anyhow::Result<()> {
    let n = 600u32;
    let img = image::RgbImage::from_fn(n, n, |x, y| {
        let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
        let d = |cx: f32, cy: f32| ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
        image::Rgb(match style {
            // Cobalt field, cream sun, a small vermilion moon.
            0 => {
                if d(0.2, 0.22) < 0.09 {
                    [236, 104, 64]
                } else if d(0.66, 0.7) < 0.3 {
                    [242, 230, 206]
                } else {
                    [34, 64, 176]
                }
            }
            // Mustard with charcoal bands.
            1 => {
                if fy > 0.58 && ((fx * 10.).floor() as i32) % 2 == 0 {
                    [34, 34, 38]
                } else {
                    [238, 186, 52]
                }
            }
            // Deep green with cream arcs.
            _ => {
                let r = d(0.0, 1.0);
                if (0.42..0.5).contains(&r) || (0.62..0.7).contains(&r) || (0.82..0.9).contains(&r) {
                    [236, 226, 204]
                } else {
                    [32, 104, 84]
                }
            }
        })
    });
    img.save(path)?;
    Ok(())
}

pub(super) fn seed(rt: &TwilightRuntime) -> anyhow::Result<()> {
    let root = rt.app().paths().cover_cache_dir.clone();
    fs::create_dir_all(&root)?;
    for (album, file, style) in [("Glass Hours", "echo-glass.png", 0), ("After Rain", "echo-rain.png", 1), ("Field Notes", "echo-field.png", 2)] {
        jacket(&root.join(file), style)?;
        let ids = rt.app().db().read(|c| {
            let mut st = c.prepare("SELECT id FROM tracks WHERE album=?1")?;
            Ok(st.query_map([album], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?)
        })?;
        for id in ids {
            library::patch_track(
                rt.app().db(),
                &id,
                &library::TrackPatch { cover_ref: Some(Some(format!("cover://{file}"))), ..Default::default() },
            )?;
        }
        rt.app().db().write(|c| {
            c.execute("UPDATE albums SET cover_ref=?1 WHERE title=?2", [format!("cover://{file}"), album.to_owned()])?;
            Ok(())
        })?;
    }
    // Uneven November listening so the calendar shows every level, plus one October day.
    let plan: [(&str, f64, i64, &str); 16] = [
        ("a12", 5400., 6, "2026-11-25"),
        ("a3", 4800., 5, "2026-11-23"),
        ("a5", 2400., 4, "2026-11-22"),
        ("a1", 900., 3, "2026-11-20"),
        ("a8", 3600., 3, "2026-11-18"),
        ("a2", 600., 2, "2026-11-17"),
        ("a12", 1500., 2, "2026-11-14"),
        ("a4", 7200., 4, "2026-11-12"),
        ("a5", 300., 1, "2026-11-11"),
        ("a3", 1800., 2, "2026-11-09"),
        ("a7", 2700., 2, "2026-11-06"),
        ("a1", 1200., 1, "2026-11-05"),
        ("a9", 400., 1, "2026-11-03"),
        ("a12", 3000., 3, "2026-11-02"),
        ("a8", 1300., 1, "2026-11-01"),
        ("a2", 1800., 9, "2026-10-18"),
    ];
    for (id, seconds, plays, day) in plan {
        let t = library::get_track_by_id(rt.app().db(), id)?.unwrap();
        let stamp = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")?
            .and_hms_opt(4, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        rt.app().stats().record_playback_event(
            &twilight_core::ListeningEventInput {
                stat_key: format!("record:{id}"),
                title: t.title,
                artist: t.artist,
                cover: None,
                cover_source: None,
                day_key: Some(day.into()),
                delta_seconds: seconds,
                delta_plays: plays,
                delta_skips: 0,
                delta_completions: 0,
                played_at_ms: Some(stamp),
            },
            "local",
            id,
            None,
        )?;
    }
    Ok(())
}

/// Keep the real queue outside the bounded previews used by Home and All Songs.
pub(super) fn seed_playback_sync(rt: &Arc<TwilightRuntime>, root: &Path) -> anyhow::Result<()> {
    let rows = (0..100).map(|i| library::TrackInput {
        id: format!("preview-{i}"),
        title: format!("00 Preview {i:03}"),
        added_at: 1_800_000_000_000 + i,
        file_path: root.join(format!("preview-{i}.wav")).to_string_lossy().into_owned(),
        source: "local".into(),
        ..Default::default()
    }).collect::<Vec<_>>();
    library::upsert_tracks(rt.app().db(), &rows)?;
    super::shelves_probe::pause_a12(rt)
}

fn shoot(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        window.refresh();
        window.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    h.update(cx, |v, w, cx| {
        hidden(w)?;
        let lp = &v.local_pages.read(cx).model;
        let controls = cx.global::<twilight_ui::audit::NativeUiAudit>().elements.clone();
        let echo = controls.iter().filter(|(k, _)| k.starts_with("echo-")).map(|(k, v)| (k.clone(), json!(v))).collect::<serde_json::Map<_, _>>();
        let state = json!({
            "count": lp.total_library_tracks,
            "recorded": lp.home_shelves.recorded,
            "rank": lp.home_shelves.rank.iter().map(|r| r.track_id.clone()).collect::<Vec<_>>(),
            "days": lp.home_shelves.days.len(),
            "current": lp.active_track_id,
            "playing": lp.playback.is_playing,
            "controls": echo,
            "viewport": [w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()],
        });
        fs::write(out.join(format!("{name}.json")), serde_json::to_vec_pretty(&state)?)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok(state)
    })?
}

fn pointer(h: H, x: f32, y: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: gpui::point(px(x), px(y)), ..Default::default() }), cx);
        Ok::<_, anyhow::Error>(())
    })?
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
    // Park the pointer in the page gutter so captures show resting states, not hover.
    pointer(h, 6., 360., cx)?;
    for _ in 0..3 {
        frame(h, cx).await?;
    }
    Ok(())
}

/// Centre of the `index`th recorded bounds for `id`, if it is inside the viewport.
fn centre(state: &Value, id: &str, index: usize) -> Option<(f32, f32)> {
    let b = state["controls"][id].as_array()?.get(index)?.as_array()?;
    let v: Vec<f32> = b.iter().filter_map(|n| n.as_f64().map(|n| n as f32)).collect();
    let (x, y) = (v[0] + v[2] / 2., v[1] + v[3] / 2.);
    let vp = state["viewport"].as_array()?;
    (y > 40. && y < vp[1].as_f64()? as f32 - 80. && v[2] > 0.).then_some((x, y))
}

async fn hover_shot(h: H, out: &Path, name: &str, at: (f32, f32), cx: &mut AsyncApp) -> anyhow::Result<()> {
    pointer(h, at.0, at.1, cx)?;
    for _ in 0..3 {
        frame(h, cx).await?;
    }
    shoot(h, out, name, cx)?;
    pointer(h, 6., 360., cx)?;
    frame(h, cx).await
}

const LONG_TITLE: &str = "1% Battery Girl 低电量少女 (Instrumental Version)";
const LONG_ARTIST: &str = "ChiliChill乐团;三Z-STUDIO;Northern Observatory";
const LONG_RANK: &str = "Meridian Radio — Night Broadcast from the Eastern Waterfront, Second Movement, with the Midnight Broadcasting Orchestra and North Pier Chamber Ensemble";

fn seed_long_names(rt: &TwilightRuntime) -> anyhow::Result<()> {
    for (id, title, artist) in [("a12", LONG_TITLE, LONG_ARTIST), ("a3", LONG_RANK, "Sofia Lin")] {
        let patch = library::TrackPatch { title: Some(title.into()), artist: Some(artist.into()), ..Default::default() };
        library::patch_track(rt.app().db(), id, &patch)?;
    }
    Ok(())
}

/// What the rolling label for `text` last painted, taken so the next read is a newer frame.
fn take_roll(text: &str, cx: &mut AsyncApp) -> Option<Value> {
    cx.update(|cx| cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.remove(&format!("roll-{text}")))
        .and_then(|v| serde_json::from_str(&v).ok())
}

/// Runs the window for `ms` the way the platform would: hidden windows get no frames of their
/// own, so one is drawn only when the last one asked for it. Returns how many were drawn.
async fn play(h: H, ms: u64, cx: &mut AsyncApp) -> anyhow::Result<usize> {
    let start = std::time::Instant::now();
    let mut drawn = 0;
    while start.elapsed().as_millis() < ms as u128 {
        drawn += cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let asked = w.simulate_next_frame(cx) > 0;
            if asked {
                w.draw(cx).clear(cx);
            }
            Ok::<_, anyhow::Error>(usize::from(asked))
        })??;
        cx.background_executor().timer(std::time::Duration::from_millis(12)).await;
    }
    Ok(drawn)
}

/// Moves the pointer and draws the frame the hover handlers ask for.
fn point_at(h: H, at: (f32, f32), cx: &mut AsyncApp) -> anyhow::Result<()> {
    pointer(h, at.0, at.1, cx)?;
    cx.update_window(h.into(), |_, w, cx| w.draw(cx).clear(cx))
}

async fn marquee(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    const GUTTER: (f32, f32) = (6., 360.);
    play(h, 2600, cx).await?;
    let mut seen = serde_json::Map::new();
    for (section, text, neighbour) in [("echo-fresh", LONG_TITLE, true), ("echo-rank", LONG_RANK, false)] {
        let mut found = None;
        for _ in 0..8 {
            let state = shoot(h, out, &format!("{section}-rest"), cx)?;
            let index = if neighbour { 0 } else { state["rank"].as_array().and_then(|r| r.iter().position(|id| id == "a3")).unwrap_or(0) };
            found = centre(&state, section, index).map(|at| (at, centre(&state, section, index + 1)));
            if found.is_some() {
                break;
            }
            scroll(h, -240., cx).await?;
        }
        let (at, next) = found.ok_or_else(|| anyhow::anyhow!("{section} never came into view"))?;
        // Let the section finish its entrance before the pointer arrives.
        play(h, 2500, cx).await?;
        shoot(h, out, &format!("{section}-rest"), cx)?;
        let idle = play(h, 500, cx).await?;
        anyhow::ensure!(take_roll(text, cx).is_none(), "{section} rolls without a pointer");

        // The label has to ask for every frame from here to the last sample.
        point_at(h, at, cx)?;
        let mut xs = Vec::new();
        for _ in 0..8 {
            play(h, 250, cx).await?;
            let v = take_roll(text, cx).ok_or_else(|| anyhow::anyhow!("{section} stopped painting: {xs:?}"))?;
            anyhow::ensure!(v["over"] == true, "{section} fits after all: {v}");
            xs.push(v["x"].as_f64().unwrap_or(-1.));
        }
        anyhow::ensure!(xs[0] == 0. && xs[7] > 30. && xs[3..].windows(2).all(|p| p[1] > p[0]), "{section} did not roll: {xs:?}");
        shoot(h, out, &format!("{section}-rolling"), cx)?;
        play(h, 2500, cx).await?;
        shoot(h, out, &format!("{section}-later"), cx)?;

        // Leaving settles the label and stops its frames.
        point_at(h, GUTTER, cx)?;
        play(h, 700, cx).await?;
        take_roll(text, cx);
        shoot(h, out, &format!("{section}-left"), cx)?;
        let after = play(h, 500, cx).await?;
        anyhow::ensure!(after <= idle, "{section} keeps drawing after the pointer left: {after} frames, {idle} before");
        anyhow::ensure!(take_roll(text, cx).is_none(), "{section} still rolls after the pointer left");

        // A name that fits stays put.
        if let Some(next) = next.filter(|_| neighbour) {
            point_at(h, next, cx)?;
            play(h, 1500, cx).await?;
            shoot(h, out, &format!("{section}-short"), cx)?;
            let still = cx.update(|cx| {
                cx.global::<twilight_ui::audit::NativeUiAudit>().values.iter().filter(|(k, _)| k.starts_with("roll-")).map(|(k, v)| (k.clone(), v.clone())).collect::<Vec<_>>()
            });
            anyhow::ensure!(!still.is_empty() && still.iter().all(|(k, v)| k.contains(LONG_ARTIST) || v.contains("\"over\":false,\"x\":0,")), "a name that fits moved: {still:?}");
            point_at(h, GUTTER, cx)?;
        }
        seen.insert(section.into(), json!({"x": xs, "idleFrames": idle, "framesAfterLeaving": after}));
    }
    fs::write(out.join("marquee.json"), serde_json::to_vec_pretty(&seen)?)?;
    Ok(())
}

async fn settled(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..60 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            let s = &v.local_pages.read(cx).model.home_shelves;
            s.recorded && !s.rank.is_empty() && !s.days.is_empty()
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("echo home data never arrived")
}

pub(super) fn run(out: PathBuf, stage: &str) -> anyhow::Result<()> {
    let dark = stage == "echo-dark";
    let motion = stage == "echo-motion";
    let sync = stage == "echo-sync";
    let rolling = stage == "echo-marquee";
    let size = if stage == "echo-narrow" { (820., 760.) } else { (1264., 727.) };
    fs::create_dir_all(&out)?;
    let dir = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", dir.path());
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        if motion || rolling {
            std::env::remove_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS");
        } else {
            std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        }
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE);
    }
    let io = tokio::runtime::Runtime::new()?;
    let tone = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    let rt = super::super::builtins_probe::init(dir.path(), tone, false, &io)?;
    seed(&rt)?;
    if sync {
        seed_playback_sync(&rt, dir.path())?;
    }
    if rolling {
        seed_long_names(&rt)?;
    }
    let tag = stage.trim_start_matches("echo-").to_string();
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
                    cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
                })?;
                if motion {
                    // Sample the entrance as it plays: each frame() is roughly a quarter second.
                    for i in 0..9 {
                        cx.update_window(h.into(), |_, w, cx| {
                            hidden(w)?;
                            w.refresh();
                            w.draw(cx).clear(cx);
                            Ok::<_, anyhow::Error>(())
                        })??;
                        shoot(h, &out, &format!("{tag}-{i}"), cx)?;
                        cx.background_executor().timer(std::time::Duration::from_millis(220)).await;
                    }
                    return Ok(());
                }
                frame(h, cx).await?;
                if size.0 != 1264. {
                    super::super::navigation_motion_probe::resize(h, size.0, size.1, cx).await?;
                }
                settled(h, cx).await?;
                if rolling {
                    pointer(h, 6., 360., cx)?;
                    return marquee(h, &out, cx).await;
                }
                pointer(h, 6., 360., cx)?;
                frame(h, cx).await?;
                let first = shoot(h, &out, &format!("{tag}-0"), cx)?;
                if sync {
                    for (control, id, playing) in [
                        ("pb-play-pause", "a12", true),
                        ("pb-next", "a1", true),
                        ("echo-play", "a1", false),
                    ] {
                        super::super::live_route_probe::press(h, control, false, cx).await?;
                        if id == "a12" {
                            h.update(cx, |v, _, cx| v.seek_seconds(91., cx))?;
                        }
                        frame(h, cx).await?;
                        shoot(h, &out, &format!("sync-{control}"), cx)?;
                        h.update(cx, |v, _, cx| {
                            let m = &v.local_pages.read(cx).model;
                            let bar = &v.shell.read(cx).model.playback;
                            let hero = m.featured_track().ok_or_else(|| anyhow::anyhow!("missing home track"))?;
                            anyhow::ensure!(
                                !m.tracks.iter().chain(&m.added_tracks).chain(&m.recent_tracks).any(|t| t.id == id),
                                "{id} in preview"
                            );
                            anyhow::ensure!(
                                bar.track_id.as_deref() == Some(id) && bar.is_playing == playing,
                                "{control} changed playback to {:?}, playing={}", bar.track_id, bar.is_playing
                            );
                            anyhow::ensure!(
                                hero.id == id && hero.title == bar.title && hero.artist == bar.artist
                                    && hero.album == bar.album && hero.cover_url == bar.cover_url,
                                "home shows {} after {control}, expected {id}", hero.id
                            );
                            anyhow::ensure!(
                                m.playback.sample_rate_hz == hero.sample_rate_hz && m.playback.bit_depth == hero.bit_depth,
                                "stale audio format after {control}"
                            );
                            anyhow::ensure!(
                                m.active_track_id == bar.track_id && m.playback.is_playing == playing
                                    && m.playback.duration_sec == bar.duration_sec
                                    && (id != "a12" || bar.position_sec >= 90.)
                                    && (m.playback.position_sec - bar.position_sec).abs() < 1.,
                                "home transport disagrees after {control}"
                            );
                            Ok::<_, anyhow::Error>(())
                        })??;
                    }
                    rt.app().playback().clear_queue()?;
                    frame(h, cx).await?;
                    h.update(cx, |v, _, cx| {
                        let m = &v.local_pages.read(cx).model;
                        anyhow::ensure!(m.active_track.is_none() && m.active_track_id.is_none());
                        anyhow::ensure!(m.featured_track() == m.added_tracks.first());
                        Ok::<_, anyhow::Error>(())
                    })??;
                    return Ok(());
                }
                for id in ["echo-play", "echo-shuffle-all", "echo-stage"] {
                    anyhow::ensure!(first["controls"].get(id).is_some(), "missing {id}: {first}");
                }
                if let Some(at) = centre(&first, "echo-play", 0) {
                    hover_shot(h, &out, &format!("{tag}-0-play"), at, cx).await?;
                }
                if !dark {
                    // The stage while music plays.
                    super::super::live_route_probe::press(h, "echo-play", false, cx).await?;
                    pointer(h, 6., 360., cx)?;
                    frame(h, cx).await?;
                    shoot(h, &out, &format!("{tag}-0-playing"), cx)?;
                    super::super::live_route_probe::press(h, "echo-play", false, cx).await?;
                    pointer(h, 6., 360., cx)?;
                    frame(h, cx).await?;
                }
                for i in 1..=6 {
                    scroll(h, -420., cx).await?;
                    let state = shoot(h, &out, &format!("{tag}-{i}"), cx)?;
                    for (id, index, name) in [("echo-figures", 2, "figure"), ("echo-fresh", 1, "fresh"), ("echo-rank", 1, "rank"), ("echo-month", 0, "month")] {
                        if let Some(at) = centre(&state, id, index) {
                            let at = if id == "echo-month" { (at.0 - 40., at.1 + 10.) } else { at };
                            let name = format!("{tag}-{i}-{name}");
                            if !out.join(format!("{name}.png")).exists() {
                                hover_shot(h, &out, &name, at, cx).await?;
                            }
                        }
                    }
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(job);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ret.lock().unwrap().take().ok_or_else(|| anyhow::anyhow!("incomplete echo capture"))?
}
