//! Hidden native GPUI integration probe. Fixtures and host events are isolated;
//! no real profile, playback, account, foreground window or OS input is used.
#[path = "rhine_native/album_content.rs"]
mod album_content;
#[path = "rhine_native/album_layout.rs"]
mod album_layout;
#[path = "rhine_native/demo.rs"]
mod demo;
#[path = "rhine_native/developer.rs"]
mod developer;
#[path = "rhine_native/handoff.rs"]
mod handoff;
#[path = "rhine_native/locate.rs"]
mod locate;
#[path = "rhine_native/lyrics.rs"]
mod lyrics;
#[path = "rhine_native/motion.rs"]
mod motion;
#[path = "rhine_native/optics.rs"]
mod optics;
#[path = "rhine_native/settings.rs"]
mod settings;
#[path = "rhine_native/titles.rs"]
mod titles;
#[path = "rhine_native/transport.rs"]
mod transport;
#[path = "rhine_native/visual_finish.rs"]
mod visual_finish;
#[path = "rhine_native/workbench.rs"]
mod workbench;
use anyhow::{Context as _, Result};
use gpui::{prelude::*, *};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use twilight_gpu_fx::rhine::CoverBitmap;
use twilight_pages::{playing_music::LyricLineModel, rhine::*};

fn hidden(w: &Window) -> Result<()> {
    let hwnd = twilight_app::capture::extract_window_hwnd(w).context("native HWND")?;
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        anyhow::ensure!(
            !IsWindowVisible(hwnd).as_bool(),
            "probe unexpectedly visible"
        );
        anyhow::ensure!(
            GetForegroundWindow() != hwnd,
            "probe unexpectedly foreground"
        );
    }
    Ok(())
}
fn resize_hidden(raw: usize, width: i32, height: i32) -> Result<()> {
    use windows::Win32::{
        Foundation::{HWND, RECT},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    };
    let hwnd = HWND(raw as *mut _);
    let mut client = RECT::default();
    let mut outer = RECT::default();
    unsafe {
        let previous = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd));
        let result = (|| -> Result<()> {
            GetClientRect(hwnd, &mut client)?;
            GetWindowRect(hwnd, &mut outer)?;
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                width + outer.right - outer.left - client.right + client.left,
                height + outer.bottom - outer.top - client.bottom + client.top,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
            )?;
            Ok(())
        })();
        SetThreadDpiAwarenessContext(previous);
        result
    }
}
async fn frame(h: WindowHandle<RhineView>, cx: &mut AsyncApp) -> Result<()> {
    for _ in 0..5 {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(Duration::from_millis(30))
            .await;
    }
    Ok(())
}
fn snap(h: WindowHandle<RhineView>, cx: &mut AsyncApp, out: &Path, name: &str) -> Result<()> {
    snap_sample(h, cx, out, name, true)
}
fn snap_sample(
    h: WindowHandle<RhineView>,
    cx: &mut AsyncApp,
    out: &Path,
    name: &str,
    redraw: bool,
) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        if redraw {
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
        }
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    h.update(cx,|v,w,cx|{hidden(w)?;
        let f=v.scene.frame(f32::from(w.viewport_size().width),f32::from(w.viewport_size().height),0.);
        std::fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&serde_json::json!({"hidden":true,"mode":format!("{:?}",v.mode),"album":v.selected_album().map(|a|&a.id),"cells":f.visible_cells(),"camera":f.camera,"preferences":v.preferences,"overview":v.scene.overview,"covers":v.scene.covers.keys().collect::<Vec<_>>(),"selectedCovers":v.scene.selected_covers.keys().collect::<Vec<_>>(),"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;
        Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
fn click(h: WindowHandle<RhineView>, cx: &mut AsyncApp, id: &str) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|b| b.first())
            .copied()
            .with_context(|| format!("missing button {id}"))?;
        let p = point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn click_background(h: WindowHandle<RhineView>, cx: &mut AsyncApp) -> Result<()> {
    // Input handlers update the root entity. Dispatch at the window level,
    // outside a RhineView update, as with every actual button click.
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let width = f32::from(w.viewport_size().width);
        let height = f32::from(w.viewport_size().height);
        let elements = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let (x, y) = [
            (width - 8., 160.),
            (width - 8., height - 45.),
            (width - 8., height * 0.6),
        ]
        .into_iter()
        .find(|(x, y)| {
            !elements
                .values()
                .flatten()
                .any(|b| *x >= b[0] && *x <= b[0] + b[2] && *y >= b[1] && *y <= b[1] + b[3])
        })
        .context("no unoccupied shelf background for keyboard focus test")?;
        let position = point(px(x), px(y));
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    anyhow::ensure!(
        args.len() == 4
            || (args.len() == 5
                && matches!(
                    args[4].as_str(),
                    "handoff"
                        | "transport"
                        | "developer"
                        | "settings"
                        | "demo"
                        | "optics"
                        | "album-layout"
                        | "album-content"
                        | "album-content-behavior"
                        | "album-content-toast"
                        | "titles"
                        | "titles-layout"
                        | "motion"
                        | "motion-layout"
                        | "visual-finish"
                        | "visual-layout-tail"
                        | "locate"
                        | "locate-key"
                )),
        "rhine_native <package-root> <library-json> <covers-dir> <new-output-directory> [handoff|transport|developer]"
    );
    let handoff_only = args.get(4).is_some_and(|mode| mode == "handoff");
    let transport_only = args.get(4).is_some_and(|mode| mode == "transport");
    let developer_only = args.get(4).is_some_and(|mode| mode == "developer");
    let settings_only = args.get(4).is_some_and(|mode| mode == "settings");
    let demo_only = args.get(4).is_some_and(|mode| mode == "demo");
    let optics_only = args.get(4).is_some_and(|mode| mode == "optics");
    let album_layout_only = args.get(4).is_some_and(|mode| mode == "album-layout");
    let album_content_only = args.get(4).is_some_and(|mode| {
        mode == "album-content" || mode == "album-content-behavior" || mode == "album-content-toast"
    });
    let album_content_toast = args
        .get(4)
        .is_some_and(|mode| mode == "album-content-toast");
    let album_content_behavior = args
        .get(4)
        .is_some_and(|mode| mode == "album-content-behavior");
    let titles_only = args
        .get(4)
        .is_some_and(|mode| mode == "titles" || mode == "titles-layout");
    let titles_layout_only = args.get(4).is_some_and(|mode| mode == "titles-layout");
    let motion_only = args.get(4).is_some_and(|mode| {
        mode == "motion" || mode == "motion-layout" || mode == "visual-finish" || mode == "visual-layout-tail" || mode == "locate" || mode == "locate-key"
    });
    let motion_layout_only = args.get(4).is_some_and(|mode| mode == "motion-layout");
    let visual_finish_only = args.get(4).is_some_and(|mode| mode == "visual-finish");
    let visual_layout_tail = args.get(4).is_some_and(|mode| mode == "visual-layout-tail");
    let locate_only = args.get(4).is_some_and(|mode| mode == "locate");
    let locate_key = args.get(4).is_some_and(|mode| mode == "locate-key");
    let package = PathBuf::from(&args[0]);
    let mut library: Page = serde_json::from_slice(&std::fs::read(&args[1])?)?;
    for album in &mut library.albums {
        album.track_count = album.tracks.len();
        album.total_duration = album.tracks.iter().map(|t| t.duration).sum();
        album.disc_count = 1;
    }
    let covers = PathBuf::from(&args[2]);
    let out = PathBuf::from(&args[3]);
    std::fs::create_dir(&out)?;
    unsafe {
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(QuitMode::Explicit);
        twilight_app::fonts::register_bundled_fonts(cx).expect("fonts");
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.set_global(twilight_ui::ActiveThemeState::default());
        cx.spawn(async move |cx| {
            let run = async {
                let events = Arc::new(Mutex::new(Vec::<String>::new()));
                let audit = events.clone();
                let h = cx.update(|cx| {
                    cx.open_window_sync(
                        WindowOptions {
                            show: false,
                            focus: false,
                            titlebar: None,
                            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                                point(px(0.), px(0.)),
                                size(px(1440.), px(960.)),
                            ))),
                            ..Default::default()
                        },
                        |_, cx| {
                            let view = cx.new(|cx| {
                                let mut prefs = RhinePreferences::default();
                                prefs.reduced = true;
                                prefs.use_default_covers = true;
                                // The visual-layout reference opens 0.2.9 with lab=0.
                                if visual_layout_tail || (!developer_only&&!settings_only&&!demo_only&&!optics_only&&!album_layout_only&&!album_content_only&&!titles_only&&!motion_only) { prefs.lighting=twilight_gpu_fx::rhine::Lighting::baseline(); }
                                if settings_only||demo_only||optics_only||album_layout_only||album_content_only||titles_only||motion_only{prefs.sound=false;prefs.bgm=false;}
                                let mut v = RhineView::new(package.clone(), prefs, cx);
                                v.replace_catalog(library.albums.clone(), library.revision, cx);
                                v.set_genres(library.genres.clone(), cx);
                                for (i, album) in library.albums.iter().enumerate() {
                                    let high = CoverBitmap::load(
                                        &covers.join(format!("cover-{}.png", i % 12)),
                                        1,
                                    );
                                    let Ok(high) = high else {
                                        assert!(!(transport_only||developer_only), "Rhine cover fixture did not load: {}", covers.join(format!("cover-{}.png", i % 12)).display());
                                        continue
                                    };
                                    let low = CoverBitmap {
                                        revision: 1,
                                        pixels: Arc::new(image::imageops::resize(
                                            high.pixels.as_ref(),
                                            256,
                                            256,
                                            image::imageops::FilterType::Lanczos3,
                                        )),
                                    };
                                    v.set_cover(album.id.clone(), low, cx);
                                    if i == 0 {
                                        v.set_selected_cover(album.id.clone(), high, cx);
                                    }
                                }
                                v.set_playback(
                                    RhinePlayback {
                                        occurrence: Some("fixture-occurrence-1".into()),
                                        current: library
                                            .albums
                                            .first()
                                            .and_then(|a| a.tracks.first())
                                            .cloned(),
                                        clock: Some(twilight_core::PlaybackClockSnapshot {
                                            track_id: library
                                                .albums
                                                .first()
                                                .and_then(|a| a.tracks.first())
                                                .map(|t| t.id.clone())
                                                .unwrap_or_default(),
                                            epoch: 1,
                                            position: 13.,
                                            duration: 240.,
                                            rate: 1.,
                                            state: twilight_core::PlaybackTransportState::Paused,
                                            revision: 1,
                                            sampled_at_ms: 0,
                                            source:
                                                twilight_core::PlaybackSampleSource::NativeTimePos,
                                            needs_resync: false,
                                        }),
                                        volume: 0.6,
                                        transition: "gapless".into(),
                                    },
                                    cx,
                                );
                                v
                            });
                            cx.subscribe(&view, move |entity, event: &RhineAction, cx| {
                                audit.lock().unwrap().push(format!("{event:?}"));
                                if transport_only && let RhineAction::Seek { seconds, .. } = event {
                                    entity.update(cx, |v, cx| {
                                        let mut playback = v.playback.clone();
                                        playback.clock.as_mut().unwrap().position = *seconds;
                                        v.set_playback(playback, cx);
                                    });
                                }
                                if let RhineAction::ReadLyrics {
                                    occurrence,
                                    generation,
                                    ..
                                } = event
                                {
                                    let lines = lyrics::document(occurrence);
                                    entity.update(cx, |v, cx| {
                                        v.set_lyrics(
                                            RhineLyrics {
                                                occurrence: occurrence.clone(),
                                                generation: *generation,
                                                status: LyricsStatus::Ready,
                                                lines: Arc::from(lines),
                                                format: "LINE SYNC".into(),
                                            },
                                            cx,
                                        )
                                    });
                                }
                            })
                            .detach();
                            view
                        },
                    )
                })?;
                let raw = h.update(cx, |_, w, _| {
                    twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize
                })?;
                cx.background_executor()
                    .spawn(async move { resize_hidden(raw, 1440, 960) })
                    .await?;
                frame(h, cx).await?;
                if handoff_only {return handoff::run(h,cx,&out).await;}
                if transport_only {return transport::run(h,cx,&out,&events).await;}
                if developer_only {return developer::run(h,cx,&out,&events,&package).await;}
                if settings_only {return settings::run(h,cx,&out,&events).await;}
                if demo_only {return demo::run(h,cx,&out,&library,&events).await;}
                if optics_only {return optics::run(h,cx,&out,&events).await;}
                if album_layout_only {return album_layout::run(h,cx,&out,&events).await;}
                if album_content_toast {return album_content::toast(h,cx,&out).await;}
                if album_content_behavior {return album_content::behavior(h,cx,&out,&events).await;}
                if album_content_only {return album_content::run(h,cx,&out,&events).await;}
                if titles_layout_only {return titles::layout(h,cx,&out,&events).await;}
                if motion_layout_only {return motion::layout(h,cx,&out,&events).await;}
                if visual_finish_only {return visual_finish::run(h,cx,&out,&events).await;}
                if visual_layout_tail {return visual_finish::layout_tail(h,cx,&out,&events).await;}
                if locate_only {return locate::run(h,cx,&out,&events).await;}
                if locate_key {return locate::key_focus(h,cx,&out,&events).await;}
                if motion_only {return motion::run(h,cx,&out,&events).await;}
                if titles_only {return titles::run(h,cx,&out,&events).await;}
                click(h, cx, "rhine-tone-Day")?;
                cx.update_window(h.into(), |_, w, cx| {
                    w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx);
                })?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v.mode)? == ReadingMode::Shelf,
                    "Enter on a focused theme button must activate that button"
                );
                click_background(h, cx)?;
                cx.update_window(h.into(), |_, w, cx| {
                    w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx);
                })?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v.mode)? == ReadingMode::Album,
                    "background click did not restore shelf keyboard focus"
                );
                click(h, cx, "rhine-back")?;
                h.update(cx, |v, _, cx| {
                    // The filled shelf extends behind empty UI space. Its real
                    // pointer selection may change the album during this test.
                    v.scene.select_album(&library.albums[0].id);
                    cx.notify();
                })?;
                frame(h, cx).await?;
                click(h, cx, "rhine-ruler-1")?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| {
                        let column = &v.scene.columns[v
                            .scene
                            .selected
                            .lane
                            .rem_euclid(v.scene.columns.len() as i32)
                            as usize];
                        v.selected_album().map(|a| a.id.as_str())
                            == column.albums.get(1).map(String::as_str)
                    })?,
                    "ruler click did not select the second album in this column"
                );
                snap(h, cx, &out, "shelf-ruler-selected")?;
                click(h, cx, "rhine-ruler-0")?;
                frame(h, cx).await?;
                snap(h, cx, &out, "shelf-day")?;
                click(h, cx, "rhine-open-album")?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v.mode)? == ReadingMode::Album,
                    "album click failed"
                );
                snap(h, cx, &out, "detail-day")?;
                for diagnostic in ["no-shadow", "no-ao", "no-dof", "smaa", "half-resolution"] {
                    h.update(cx, |v, _, cx| {
                        v.scene.quality = Default::default();
                        match diagnostic {
                            "no-shadow" => v.scene.quality.shadow_size = 0,
                            "no-ao" => v.scene.quality.ao_samples = 0,
                            "no-dof" => v.scene.quality.depth_of_field = 0.,
                            "smaa" => v.scene.quality.antialias = "smaa".into(),
                            _ => {
                                v.scene.quality.transmission = 0.5;
                                v.scene.quality.ao_resolution = 0.5;
                                v.scene.quality.scale = 75.;
                            }
                        }
                        cx.notify();
                    })?;
                    frame(h, cx).await?;
                    snap(h, cx, &out, &format!("detail-quality-{diagnostic}"))?;
                }
                h.update(cx, |v, _, _| v.scene.quality = Default::default())?;
                click(h, cx, "rhine-open-lyrics")?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v.mode)? == ReadingMode::Lyrics,
                    "lyrics click failed"
                );
                snap(h, cx, &out, "lyrics-day")?;
                lyrics::exercise(h, cx, &out, &events).await?;
                click(h, cx, "rhine-back")?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v.mode)? == ReadingMode::Album,
                    "lyrics return lost album mode"
                );
                click(h, cx, "rhine-back")?;
                frame(h, cx).await?;
                click(h, cx, "rhine-overview-toggle")?;
                frame(h, cx).await?;
                snap(h, cx, &out, "overview-day")?;
                let overview_lane = h.update(cx, |v, _, _| v.scene.selected.lane)?;
                click(h, cx, "rhine-overview-1")?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v.scene.overview
                        && v.scene
                            .selected
                            .lane
                            .rem_euclid(v.scene.columns.len() as i32)
                            == 1)?,
                    "overview name must focus column while staying in overview"
                );
                snap(h, cx, &out, "overview-column-expanded")?;
                click(h, cx, "rhine-overview-enter-1")?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    !h.update(cx, |v, _, _| v.scene.overview)?
                        && h.update(cx, |v, _, _| v.mode)? == ReadingMode::Shelf,
                    "overview arrow must return to near shelf"
                );
                h.update(cx, |v, _, cx| {
                    v.scene.select_album(&library.albums[0].id);
                    cx.notify();
                })?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v.scene.selected.lane)? == overview_lane,
                    "restore reference column failed"
                );
                click(h, cx, "rhine-overview-toggle")?;
                frame(h, cx).await?;
                click(h, cx, "rhine-overview-return")?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    !h.update(cx, |v, _, _| v.scene.overview)?,
                    "overview return stayed active"
                );
                click(h, cx, "rhine-tone-Night")?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v.preferences.theme)?
                        == twilight_gpu_fx::rhine::ArchiveTone::Night,
                    "night theme click failed"
                );
                snap(h, cx, &out, "shelf-night")?;
                click(h, cx, "rhine-open-album")?;
                frame(h, cx).await?;
                snap(h, cx, &out, "detail-night")?;
                click(h, cx, "rhine-open-lyrics")?;
                frame(h, cx).await?;
                snap(h, cx, &out, "lyrics-night")?;
                h.update(cx, |v, _, cx| {
                    v.show_workspace(WorkspacePage::Appearance, cx)
                })?;
                frame(h, cx).await?;
                snap(h, cx, &out, "settings-night")?;
                h.update(cx, |v, _, cx| v.back(cx))?;
                cx.background_executor()
                    .spawn(async move { resize_hidden(raw, 390, 844) })
                    .await?;
                frame(h, cx).await?;
                snap(h, cx, &out, "lyrics-night-portrait")?;
                h.update(cx, |v, _, cx| {
                    v.back(cx);
                    v.back(cx);
                    v.scene.overview = true;
                    cx.notify();
                })?;
                frame(h, cx).await?;
                snap(h, cx, &out, "overview-night-portrait-artists")?;
                click(h, cx, "rhine-overview-artist-0")?;
                frame(h, cx).await?;
                anyhow::ensure!(
                    !h.update(cx, |v, _, _| v.scene.overview)?
                        && h.update(cx, |v, _, _| v.mode)? == ReadingMode::Shelf,
                    "portrait artist did not return to shelf"
                );
                h.update(cx, |v, _, cx| v.open_lyrics(cx))?;
                cx.background_executor()
                    .spawn(async move { resize_hidden(raw, 1440, 960) })
                    .await?;
                h.update(cx, |v, _, cx| {
                    v.back(cx);
                    v.back(cx);
                    v.scene.covers = Arc::default();
                    v.scene.selected_covers = Arc::default();
                    v.preferences.use_default_covers = false;
                    v.save_preferences(cx);
                    v.open_album(cx);
                })?;
                frame(h, cx).await?;
                snap(h, cx, &out, "detail-generated-cover")?;
                h.update(cx, |v, _, cx| {
                    v.back(cx);
                    let mut playback = v.playback.clone();
                    playback.current = Some(Track {
                        id: library.albums[0].tracks[0].id.clone(),
                        source: "fixture-remote-provider".into(),
                        album_id: "remote:album".into(),
                        album: "陌生的星河 / Beyond the Stars".into(),
                        title: "远方的回声".into(),
                        artist: "External Ensemble".into(),
                        duration: 240.,
                        ..Default::default()
                    });
                    playback.occurrence = Some("external-occurrence".into());
                    v.set_playback(playback, cx);
                    let cover = CoverBitmap::load(&covers.join("cover-7.png"), 77).unwrap();
                    v.set_playback_cover("external-occurrence", cover, cx);
                    // Cover completion precedes opening Lyrics. A source with
                    // the same bare ID must retain this external CD and cover.
                    v.open_lyrics(cx);
                })?;
                frame(h, cx).await?;
                snap(h, cx, &out, "lyrics-external-playback")?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v.scene.display_album.is_some())?,
                    "external playback missing archive"
                );
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v
                        .scene
                        .display_album
                        .as_ref()
                        .and_then(|id| v.scene.selected_covers.get(id))
                        .is_some_and(|c| c.revision == 77))?,
                    "external cover loaded on shelf was discarded"
                );
                h.update(cx, |v, _, cx| {
                    v.set_playback_cover(
                        "stale-occurrence",
                        CoverBitmap::load(&covers.join("cover-1.png"), 99).unwrap(),
                        cx,
                    )
                })?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v
                        .scene
                        .display_album
                        .as_ref()
                        .and_then(|id| v.scene.selected_covers.get(id))
                        .is_some_and(|c| c.revision == 77))?,
                    "stale external cover replaced current cover"
                );
                // Read the actual ink, not only the CPU texture table. An earlier
                // shader selected a blank atlas tile even though revision 77 existed.
                h.update(cx,|v,_,cx|{
                    v.set_playback_cover("external-occurrence",CoverBitmap::load(&covers.join("cover-0.png"),78).unwrap(),cx);
                })?;
                frame(h,cx).await?;
                snap(h,cx,&out,"lyrics-external-replaced")?;
                let before=image::open(out.join("lyrics-external-playback.png"))?.into_rgb8();
                let after=image::open(out.join("lyrics-external-replaced.png"))?.into_rgb8();
                let mut delta=0u64;
                let mut count=0u64;
                for y in (345..605).step_by(4){for x in (150..470).step_by(4){
                    for channel in 0..3{delta+=u64::from(before.get_pixel(x,y)[channel].abs_diff(after.get_pixel(x,y)[channel]));count+=1;}
                }}
                let mean=delta as f64/count as f64;
                anyhow::ensure!(mean>15.,"replacing the external artwork did not change the visible CD: mean channel difference {mean}");
                std::fs::write(out.join("external-print-receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"occurrence":"external-occurrence","staleRejected":true,"originalRevision":77,"replacementRevision":78,"sourceKeys":["cover-7","cover-0"],"withDefaultJackets":false,"meanVisibleChannelDifference":mean,"sampledChannels":count,"bounds":[150,345,470,605]}))?)?;
                h.update(cx, |v, _, cx| {
                    v.back(cx);
                    v.replace_catalog(Vec::new(), 2, cx);
                })?;
                frame(h, cx).await?;
                snap(h, cx, &out, "empty-library")?;
                h.update(cx, |v, _, cx| v.open_lyrics(cx))?;
                frame(h, cx).await?;
                snap(h, cx, &out, "empty-library-external-lyrics")?;
                anyhow::ensure!(
                    h.update(cx, |v, _, _| v.albums.is_empty())?,
                    "external playback mutated catalog"
                );
                h.update(cx, |v, _, cx| {
                    v.back(cx);
                    v.replace_catalog(library.albums.clone(), library.revision, cx);
                    v.preferences.theme = twilight_gpu_fx::rhine::ArchiveTone::Day;
                    v.preferences.use_default_covers = true;
                    v.save_preferences(cx);
                })?;
                for (name, phase, time) in [
                    ("opening-access", "film", 3.2),
                    ("opening-logo", "film", 5.1),
                    ("opening-application", "film", 9.0),
                    ("opening-scan", "film", 15.5),
                    ("opening-welcome", "film", 19.2),
                    ("opening-waiting", "waiting", 21.92),
                    ("opening-entry", "entry", 3.2),
                    ("opening-reveal", "reveal", 0.35),
                    ("opening-error", "error", 21.92),
                ] {
                    h.update(cx, |v, _, _| {
                        v.ready = false;
                        v.status = "正在读取音乐库…".into();
                    })?;
                    h.update(cx, |v, _, cx| v.capture_opening_sample(phase, time, cx))?;
                    frame(h, cx).await?;
                    snap(h, cx, &out, name)?;
                }
                h.update(cx, |v, _, cx| {
                    v.ready = true;
                    v.capture_opening_sample("resume", 0., cx)
                })?;
                workbench::run(h, cx, &out).await?;
                std::fs::write(
                    out.join("events.json"),
                    serde_json::to_vec_pretty(&*events.lock().unwrap())?,
                )?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(run);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .context("probe never finished")?
}
