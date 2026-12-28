//! Capture the Apple Music style playing page in the states that matter for its look and motion.
//! Usage: playing_apple_page OUT [COVER]. Without a cover the example paints one.
#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use gpui::prelude::*;
    use gpui::{App, Bounds, MouseButton, WindowBounds, point, px, size};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use twilight_core::NowPlayingLayout;
    use twilight_gpu_fx::cover_drift::DriftCover;
    use twilight_pages::playing_music::{
        LyricLineModel, LyricVoiceLane, LyricVoiceLayerModel, LyricWordItem, PlayingMusicView,
        PlayingMusicViewModel,
    };

    fn sung(start: f64, end: f64, words: &[&str], translation: &str) -> LyricLineModel {
        let share = (end - start) / words.len() as f64;
        LyricLineModel {
            start_sec: Some(start),
            timed: true,
            text: words.concat(),
            words: words
                .iter()
                .enumerate()
                .map(|(i, text)| LyricWordItem {
                    text: (*text).into(),
                    start_sec: start + share * i as f64,
                    end_sec: start + share * (i + 1) as f64,
                })
                .collect(),
            translation: (!translation.is_empty()).then(|| translation.into()),
            ..Default::default()
        }
    }
    fn song() -> Vec<LyricLineModel> {
        let duet = |line: LyricLineModel, lane| LyricVoiceLayerModel { text: line.text, words: line.words, lane, ..Default::default() };
        vec![
            sung(8., 11., &["Paper ", "lanterns ", "on ", "the ", "water"], "水面上的纸灯笼"),
            sung(11.5, 15., &["I ", "keep ", "the ", "window ", "open ", "for ", "the ", "last ", "of ", "the ", "light"], "我为最后一缕光留着窗"),
            sung(15.5, 18., &["夜", "色", "落", "在", "旧", "唱", "片", "上"], ""),
            sung(18.4, 22., &["Slow", "ly"], "慢慢地"),
            sung(22.4, 25., &["We ", "were ", "never ", "in ", "a ", "hurry"], "我们从不着急"),
            sung(25.4, 28., &["回", "声", "绕", "过", "长", "长", "的", "街"], ""),
            sung(40., 43., &["Hold ", "the ", "note ", "until ", "it ", "fades"], "把这个音留到它消散"),
            LyricLineModel {
                start_sec: Some(44.),
                timed: true,
                text: "Are you still there".into(),
                voices: vec![
                    duet(sung(44., 46., &["Are ", "you ", "still ", "there"], ""), LyricVoiceLane::Start),
                    duet(sung(45., 48., &["I ", "never ", "left ", "the ", "room ", "with ", "all ", "the ", "paper ", "stars"], ""), LyricVoiceLane::End),
                ],
                ..Default::default()
            },
            sung(49., 52., &["Till ", "the ", "morning ", "finds ", "us ", "here"], "直到清晨找到我们"),
        ]
    }
    /// Dark reds, browns and greyed blues with some brushwork, close to an oil painting.
    fn paint(path: &Path) -> anyhow::Result<()> {
        let blobs = [
            (0.2, 0.25, 0.42, [118., 26., 30.]),
            (0.78, 0.2, 0.36, [70., 84., 104.]),
            (0.55, 0.55, 0.3, [142., 92., 58.]),
            (0.18, 0.8, 0.34, [66., 40., 72.]),
            (0.85, 0.82, 0.38, [96., 30., 34.]),
        ];
        image::RgbaImage::from_fn(900, 900, |x, y| {
            let (u, v) = (x as f32 / 900., y as f32 / 900.);
            let stroke = ((u * 61. + (v * 23.).sin() * 2.4).sin() * (v * 47. + (u * 17.).cos() * 3.).sin()) * 13.;
            let (mut sum, mut c) = (0.05, [30. * 0.05, 20. * 0.05, 22. * 0.05]);
            for (bx, by, r, ink) in blobs {
                let w = (-((u - bx).powi(2) + (v - by).powi(2)) / (r * r * 0.5)).exp();
                sum += w;
                (0..3).for_each(|i| c[i] += ink[i] * w);
            }
            let [r, g, b] = c.map(|k| (k / sum + stroke).clamp(0., 255.) as u8);
            image::Rgba([r, g, b, 255])
        })
        .save(path)?;
        Ok(())
    }

    let mut args = std::env::args_os().skip(1);
    let out = PathBuf::from(args.next().ok_or_else(|| anyhow::anyhow!("expected output directory"))?);
    std::fs::create_dir_all(&out)?;
    let cover = match args.next() {
        Some(path) => PathBuf::from(path),
        None => {
            let path = std::path::absolute(&out)?.join("cover.png");
            paint(&path)?;
            path
        }
    };
    let outcome = Arc::new(Mutex::new(None));
    let result = outcome.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        twilight_app::fonts::register_bundled_fonts(cx).expect("bundled fonts");
        let mut options = twilight_app::app_controller::main_window_options(cx);
        // Same proportions as the 1996x1248 reference.
        options.window_bounds = Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(800.)), cx)));
        cx.open_window_sync(options, move |window, cx| {
            cx.new(|cx: &mut gpui::Context<PlayingMusicView>| {
                let mut page = PlayingMusicView::new(
                    PlayingMusicViewModel {
                        track_title: "Paper Lanterns".into(),
                        track_album: "Night Garden".into(),
                        track_artist: "Echo Quartet / Mira Vale".into(),
                        duration_sec: 214.,
                        position_sec: 12.6,
                        is_playing: true,
                        cover_url: Some(cover.to_string_lossy().into_owned()),
                        lines: song(),
                        show_translation: false,
                        ..Default::default()
                    },
                    Default::default(),
                );
                page.stage.layout = NowPlayingLayout::AppleMusic;
                page.stage.volume = 0.6;
                page.stage.drift_loader = Some(Arc::new(|url| {
                    let image = image::open(url?).ok()?;
                    Some(DriftCover::from_rgba(&image.into_rgba8()))
                }));
                let shot = Arc::new({
                    let out = out.clone();
                    move |name: &str| out.join(format!("{name}.png"))
                });
                cx.spawn_in(window, async move |weak, cx| {
                    let run = async {
                        let hwnd = weak
                            .update_in(cx, |_, window, _| twilight_app::capture::extract_window_hwnd(window).map(|h| h.0 as isize))?
                            .ok_or_else(|| anyhow::anyhow!("no native window"))?;
                        type Change = fn(&mut PlayingMusicView);
                        let steps: [(&str, f64, u64, Change); 9] = [
                            ("1-singing", 11.2, 2000, |_| {}),
                            ("2-held-word", 18., 1600, |_| {}),
                            ("3-translation", 22., 1500, |v| v.show_lyric_layers(true, false)),
                            ("4-break", 30., 2500, |v| v.show_lyric_layers(false, false)),
                            ("5-duet", 43.6, 1500, |_| {}),
                            ("6-paused", 45., 1300, |v| v.model.is_playing = false),
                            ("7-no-lyrics", 45., 2600, |v| { v.model.is_playing = true; v.model.lines.clear(); v.lyrics_changed(); }),
                            ("8-lyrics-back", 11.2, 1500, |v| { v.model.lines = song(); v.lyrics_changed(); }),
                            ("9-classic", 11.2, 1500, |v| v.stage.layout = NowPlayingLayout::Classic),
                        ];
                        // Reports the position in small steps, as the player does.
                        let play = async |cx: &mut gpui::AsyncWindowContext, from: f64, millis: u64| {
                            let started = Instant::now();
                            loop {
                                let t = started.elapsed();
                                weak.update_in(cx, |v, _, cx| {
                                    v.model.position_sec = from + if v.model.is_playing { t.as_secs_f64() } else { 0. };
                                    cx.notify();
                                })?;
                                if t.as_millis() as u64 >= millis {
                                    return Ok::<(), anyhow::Error>(());
                                }
                                cx.background_executor().timer(Duration::from_millis(20)).await;
                            }
                        };
                        let capture = async |cx: &mut gpui::AsyncWindowContext, name: &str| {
                            let file = shot(name);
                            let stats = cx
                                .background_executor()
                                .spawn(async move { twilight_app::capture::capture_hwnd_raw_to_png(hwnd, &file) })
                                .await?;
                            anyhow::ensure!(stats.non_black_pixels > 0, "empty frame");
                            Ok(())
                        };
                        for (name, at, millis, change) in steps {
                            weak.update_in(cx, |v, _, _| change(v))?;
                            play(cx, at, millis).await?;
                            capture(cx, name).await?;
                        }
                        weak.update_in(cx, |v, _, _| v.stage.layout = NowPlayingLayout::AppleMusic)?;
                        // The ripple from one line to the next, caught a little later each time.
                        for after in [0, 80, 160, 260, 400, 700] {
                            play(cx, 13.9, 1600 + after).await?;
                            capture(cx, &format!("move-{after}")).await?;
                        }
                        // Menus, opened the way a pointer does.
                        for (name, x, y, button) in [
                            ("menu-more", 0.6, 0.12, MouseButton::Right),
                            ("menu-closed", 0.6, 0.05, MouseButton::Left),
                            ("menu-volume", 0.1734, 0.868, MouseButton::Left),
                        ] {
                            // The page itself handles the events, so it must not be borrowed here.
                            cx.update(|window, cx| {
                                let view = window.viewport_size();
                                let position = point(view.width * x, view.height * y);
                                for event in [
                                    gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position, ..Default::default() }),
                                    gpui::PlatformInput::MouseDown(gpui::MouseDownEvent { button, position, click_count: 1, ..Default::default() }),
                                    gpui::PlatformInput::MouseUp(gpui::MouseUpEvent { button, position, click_count: 1, ..Default::default() }),
                                ] {
                                    window.dispatch_event(event, cx);
                                }
                            })?;
                            cx.background_executor().timer(Duration::from_millis(500)).await;
                            capture(cx, name).await?;
                        }
                        Ok::<(), anyhow::Error>(())
                    }
                    .await;
                    *result.lock().unwrap() = Some(run);
                    let _ = cx.update(|_, cx| cx.quit());
                })
                .detach();
                page
            })
        })
        .expect("open fixture window");
        cx.activate(true);
    });
    let captured = outcome
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("fixture closed before capture"))?;
    captured
}
#[cfg(not(windows))]
fn main() {
    eprintln!("requires Windows desktop capture");
}
