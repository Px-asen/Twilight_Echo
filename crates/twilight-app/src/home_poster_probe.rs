//! Poster home: isolated library, seeded covers and a month of real listening writes, captured top to bottom.
use super::*;
use gpui::{PlatformInput, ScrollDelta, ScrollEvent};
use twilight_core::twilight_db::library;

/// Flat two-tone jackets so real artwork and generated jackets can be judged side by side.
fn jacket(path: &Path, bg: [u8; 3], fg: [u8; 3], disc: bool) -> anyhow::Result<()> {
    let n = 480u32;
    let img = image::RgbImage::from_fn(n, n, |x, y| {
        let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
        let on = if disc {
            let (dx, dy) = (fx - 0.5, fy - 0.62);
            (dx * dx + dy * dy).sqrt() < 0.3 || fy > 0.86
        } else {
            (fx + fy) % 0.5 < 0.18 && fy > 0.35
        };
        image::Rgb(if on { fg } else { bg })
    });
    img.save(path)?;
    Ok(())
}

fn seed(rt: &TwilightRuntime) -> anyhow::Result<()> {
    let root = rt.app().paths().cover_cache_dir.clone();
    fs::create_dir_all(&root)?;
    jacket(&root.join("poster-glass.png"), [236, 228, 214], [24, 66, 160], true)?;
    jacket(&root.join("poster-rain.png"), [28, 30, 34], [244, 196, 48], false)?;
    for (album, file) in [("Glass Hours", "poster-glass.png"), ("After Rain", "poster-rain.png")] {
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
        let poster = controls.keys().filter(|k| k.starts_with("poster-") || k.starts_with("home-")).cloned().collect::<Vec<_>>();
        let state = json!({
            "count": lp.total_library_tracks,
            "albums": lp.home_shelves.album_count,
            "artists": lp.home_shelves.artist_count,
            "recorded": lp.home_shelves.recorded,
            "rank": lp.home_shelves.rank.iter().map(|r| r.track_id.clone()).collect::<Vec<_>>(),
            "days": lp.home_shelves.days.len(),
            "controls": poster,
            "viewport": [w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()],
        });
        fs::write(out.join(format!("{name}.json")), serde_json::to_vec_pretty(&state)?)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok(state)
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
        // Park the pointer in the page gutter so captures show resting states, not hover.
        w.dispatch_event(
            PlatformInput::MouseMove(gpui::MouseMoveEvent { position: gpui::point(px(6.), px(360.)), ..Default::default() }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    for _ in 0..4 {
        frame(h, cx).await?;
    }
    Ok(())
}

async fn settled(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..60 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            let s = &v.local_pages.read(cx).model.home_shelves;
            s.recorded && s.album_count > 0 && !s.days.is_empty()
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("poster home data never arrived")
}

pub(super) fn run(out: PathBuf, dark: bool, size: (f32, f32)) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let dir = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", dir.path());
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE);
    }
    let io = tokio::runtime::Runtime::new()?;
    let tone = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    let rt = super::super::builtins_probe::init(dir.path(), tone, false, &io)?;
    seed(&rt)?;
    rt.app().settings().activate_builtin_theme(twilight_theme::BuiltInThemePresetId::FlatPoster)?;
    let tag = if dark { "dark" } else if size.0 < 1200. { "narrow" } else { "light" };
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
                    o.show = false;
                    o.focus = false;
                    o.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        gpui::size(px(size.0), px(size.1)),
                    )));
                    cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
                })?;
                frame(h, cx).await?;
                if size.0 != 1264. {
                    super::super::navigation_motion_probe::resize(h, size.0, size.1, cx).await?;
                }
                settled(h, cx).await?;
                let first = shoot(h, &out, &format!("{tag}-0"), cx)?;
                for id in ["poster-play", "poster-shuffle"] {
                    anyhow::ensure!(
                        first["controls"].as_array().is_some_and(|c| c.iter().any(|k| k == id)),
                        "missing {id}: {first}"
                    );
                }
                // Pointer positions follow the 1264px reference layout; narrow captures skip them.
                let hovers: &[(usize, f32, f32)] =
                    if size.0 >= 1200. { &[(1, 480., 280.), (2, 620., 150.), (3, 300., 175.), (4, 240., 360.)] } else { &[] };
                for i in 1..=9 {
                    scroll(h, -480., cx).await?;
                    shoot(h, &out, &format!("{tag}-{i}"), cx)?;
                    if let Some((_, x, y)) = hovers.iter().find(|(n, _, _)| *n == i) {
                        let (x, y) = (*x, *y);
                        cx.update_window(h.into(), |_, w, cx| {
                            hidden(w)?;
                            w.dispatch_event(
                                PlatformInput::MouseMove(gpui::MouseMoveEvent { position: gpui::point(px(x), px(y)), ..Default::default() }),
                                cx,
                            );
                            Ok::<_, anyhow::Error>(())
                        })??;
                        for _ in 0..4 {
                            frame(h, cx).await?;
                        }
                        shoot(h, &out, &format!("{tag}-{i}-hover"), cx)?;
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
    ret.lock().unwrap().take().ok_or_else(|| anyhow::anyhow!("incomplete poster capture"))?
}
