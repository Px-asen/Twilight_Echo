use super::*;
use gpui::{AsyncApp, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
use serde_json::{Value, json};
use std::path::Path;
type H = WindowHandle<TwilightDesktopApp>;

fn click(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get("pb-cover")
            .and_then(|a| a.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing actual cover button"))?;
        let p = gpui::point(px(b[0] + b[2] * 0.5), px(b[1] + b[3] * 0.5));
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: p,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: p,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn frames(
    h: H,
    name: &str,
    reverse_at: Option<f64>,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<Vec<Value>> {
    let t = Instant::now();
    let mut shots = Vec::new();
    let mut reversed = false;
    loop {
        let (mut s, img) = cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let mut s: Value = serde_json::from_str(&audit.values["shared-artwork"])?;
            s["scale"] = w.scale_factor().into();
            s["viewport"] = json!([
                w.viewport_size().width.as_f32(),
                w.viewport_size().height.as_f32()
            ]);
            anyhow::ensure!(w.is_visible(), "window not presented");
            let hwnd = crate::capture::extract_window_hwnd(w).unwrap();
            anyhow::ensure!(
                unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } != hwnd,
                "foreground changed"
            );
            Ok::<_, anyhow::Error>((s, w.render_to_image()?))
        })??;
        let ms = t.elapsed().as_secs_f64() * 1000.;
        s["ms"] = ms.into();
        if !reversed && reverse_at.is_some_and(|v| ms >= v) && s["flight"].is_array() {
            click(h, cx)?;
            reversed = true;
        }
        shots.push((s, img));
        if ms >= 950. && shots.len() >= 3 {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(9))
            .await;
    }
    let mut records = Vec::new();
    for (i, (mut s, im)) in shots.into_iter().enumerate() {
        let file = format!("{name}-{i:02}.png");
        im.save(out.join(&file))?;
        s["file"] = file.into();
        records.push(s);
    }
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&records)?,
    )?;
    Ok(records)
}
fn artwork(path: &Path) -> anyhow::Result<()> {
    image::RgbImage::from_fn(512, 512, |x, y| {
        let x = x as f32;
        let y = y as f32;
        let col = if (0..6)
            .any(|i| (y - (320. + 40. * i as f32 - (x + 20.) * 140. / 580.)).abs() < 4.1)
        {
            [198, 226, 223]
        } else if (x - 348.).powi(2) + (y - 140.).powi(2) < 72. * 72. {
            [244, 210, 166]
        } else {
            [41, 73, 86]
        };
        image::Rgb(col)
    })
    .save(path)?;
    Ok(())
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::tempdir_in(&out)?;
    unsafe { std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.path()) };
    let path = out.join("artwork.png");
    artwork(&path)?;
    let url = path.canonicalize()?.to_string_lossy().into_owned();
    let result = Arc::new(Mutex::new(None));
    let ret = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.spawn(async move |cx| {
            let job = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.show = false;
                    o.focus = false;
                    o.window_bounds = Some(WindowBounds::Windowed(Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        size(px(1280.), px(850.)),
                    )));
                    cx.open_window_sync(o, |w, cx| {
                        cx.new(|cx| {
                            let v = TwilightDesktopApp::new(None, w, cx);
                            v.shell.update(cx, |s, cx| {
                                let m = &mut s.model;
                                m.playback.track_id = Some("surface-track".into());
                                m.playback.cover_url = Some(url.clone());
                                m.playback.title = "潮汐与月".into();
                                m.playback.artist = "林晚".into();
                                m.playback.album = "潮汐".into();
                                m.playback.duration_sec = 263.;
                                m.playback.position_sec = 25.;
                                m.playback.is_playing = false;
                                m.bar_motion_ms = 280;
                                cx.notify();
                            });
                            v.playing_music.update(cx, |p, cx| {
                                p.model.track_title = "潮汐与月".into();
                                p.model.track_album = "潮汐".into();
                                p.model.track_artist = "林晚".into();
                                p.model.cover_url = Some(url.clone());
                                p.model.duration_sec = 263.;
                                p.model.position_sec = 25.;
                                p.stage.backdrop = twilight_core::NowPlayingBackground::Solid;
                                p.model.lines = [
                                    "潮水轻轻漫过岸边",
                                    "月光落在你的身旁",
                                    "所有声音慢慢走远",
                                    "留一盏灯，陪夜晚",
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(i, text)| twilight_pages::playing_music::LyricLineModel {
                                    row_key: format!("fixture-{i}"),
                                    start_sec: Some(i as f64 * 20.),
                                    end_sec: Some((i + 1) as f64 * 20.),
                                    timed: true,
                                    text: text.to_owned(),
                                    translation: None,
                                    romanization: None,
                                    words: vec![],
                                    voices: vec![],
                                })
                                .collect();
                                p.lyrics_changed();
                                cx.notify();
                            });
                            v.dialogs_host
                                .update(cx, |d, _| d.model.active_dialog = None);
                            v
                        })
                    })
                })?;
                h.update(cx, |_, w, _| {
                    crate::capture::present_motion_fixture(w, 1280., 850.)
                })??;
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                super::navigation_motion_probe::resize(h, 1280., 850., cx).await?;
                frames(h, "library", None, &out, cx).await?;
                click(h, cx)?;
                let enter = frames(h, "enter", None, &out, cx).await?;
                click(h, cx)?;
                let exit = frames(h, "close", None, &out, cx).await?;
                click(h, cx)?;
                let reverse = frames(h, "reversed", Some(85.), &out, cx).await?;
                let in_flight = |f: &Value| f["flight"].is_array();
                anyhow::ensure!(
                    enter.iter().any(in_flight) && exit.iter().any(in_flight),
                    "missing shared painter on enter/leave"
                );
                anyhow::ensure!(
                    enter.last().unwrap()["open"] == true
                        && exit.last().unwrap()["open"] == false
                        && reverse.last().unwrap()["open"] == false,
                    "route did not settle"
                );
                anyhow::ensure!(
                    enter.iter().any(|f| f["movingPage"] == true)
                        && exit.iter().any(|f| f["movingPage"] == true),
                    "missing page fade"
                );
                let initial = h.update(cx, |v, _, cx| {
                    let m = &v.shell.read(cx).model.playback;
                    json!([m.track_id, m.position_sec, m.is_playing])
                })?;
                anyhow::ensure!(
                    initial == json!(["surface-track", 25., false]),
                    "playback changed: {initial}"
                );
                for (name, mode, cover) in [
                    ("reduced", 120, true),
                    ("off", 0, true),
                    ("no-art", 280, false),
                ] {
                    h.update(cx, |v, _, cx| {
                        v.set_playing_page_open(true, cx);
                        v.shell.update(cx, |s, cx| {
                            s.model.bar_motion_ms = mode;
                            if !cover {
                                s.model.playback.cover_url = None;
                            }
                            cx.notify();
                        });
                        if !cover {
                            v.playing_music.update(cx, |p, cx| {
                                p.model.cover_url = None;
                                cx.notify();
                            });
                        }
                    })?;
                    let states = frames(h, name, None, &out, cx).await?;
                    anyhow::ensure!(states.iter().all(|f| !in_flight(f)), "{name} moved artwork");
                    if mode == 120 {
                        anyhow::ensure!(
                            states.iter().any(|f| f["movingPage"] == true),
                            "reduced mode lost its 100ms fade"
                        );
                    }
                    if mode == 0 {
                        anyhow::ensure!(
                            states.iter().all(|f| f["movingPage"] != true),
                            "off faded player"
                        );
                    }
                    h.update(cx, |v, _, cx| v.set_playing_page_open(false, cx))?;
                    cx.background_executor()
                        .timer(Duration::from_millis(450))
                        .await;
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *result.lock().unwrap() = Some(job);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe did not finish"))?
}
