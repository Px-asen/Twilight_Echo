//! Hidden production window: change songs while the audio takes a long time to open, and measure
//! how long the UI thread stops and how soon the new song is shown.
use super::lyrics_settings_probe::{frame, hidden};
use super::*;
use gpui::AsyncApp;
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::tae::ffi::{InputProvider, SeekableInputStream};
use twilight_pages::local_pages::catalog_table::Gesture;
type H = WindowHandle<TwilightDesktopApp>;

const OPENING: Duration = Duration::from_millis(1500);
/// One switch opens its source more than once, so allow several slow opens before it settles.
const SETTLED: Duration = Duration::from_millis(1500 * 4);
/// One UI tick is 50 ms. Anything well above that is visible as a freeze.
const STALL_LIMIT_MS: u128 = 250;

/// Stands in for a slow stream or device, then lets the engine open the local file itself.
struct SlowOpen;
impl InputProvider for SlowOpen {
    fn open(&self, _source: &str) -> Option<Box<dyn SeekableInputStream>> {
        std::thread::sleep(OPENING);
        None
    }
}

/// Opens slowly and then has nothing to play, like a stream that timed out.
struct Broken;
impl SeekableInputStream for Broken {
    fn size(&self) -> i64 {
        -1
    }
    fn read_at(&self, _offset: u64, _dst: &mut [u8]) -> i32 {
        -1
    }
}
struct FailedOpen;
impl InputProvider for FailedOpen {
    fn open(&self, _source: &str) -> Option<Box<dyn SeekableInputStream>> {
        std::thread::sleep(OPENING);
        Some(Box::new(Broken))
    }
}

fn shown(h: H, cx: &mut AsyncApp) -> anyhow::Result<Option<String>> {
    h.update(cx, |v, _, cx| v.shell.read(cx).model.playback.track_id.clone())
}

/// Wakes on the UI thread every few milliseconds and keeps drawing. A late wake is time the
/// window could not react.
async fn watch(h: H, started: Instant, from: Option<String>, cx: &mut AsyncApp) -> anyhow::Result<(u128, Option<u128>)> {
    let (mut stall, mut changed, mut last, mut drawn) = (0, None, Instant::now(), Instant::now());
    while started.elapsed() < SETTLED {
        cx.background_executor().timer(Duration::from_millis(5)).await;
        stall = stall.max(last.elapsed().as_millis());
        last = Instant::now();
        if drawn.elapsed() > Duration::from_millis(100) {
            draw(h, cx)?;
            drawn = Instant::now();
        }
        if changed.is_none() && shown(h, cx)? != from {
            changed = Some(started.elapsed().as_millis());
        }
    }
    Ok((stall, changed))
}

/// Each open view polls something else, so press "next" with every common one on screen.
async fn next_button(h: H, cx: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    use twilight_shell::view_model::HifiPanelTab as Tab;
    let mut runs = Vec::new();
    for view in ["home", "queue", "signal", "output", "tools", "playing"] {
        h.update(cx, |v, w, cx| {
            let hifi = |v: &mut TwilightDesktopApp, tab, w: &mut Window, cx: &mut Context<TwilightDesktopApp>| {
                if !v.shell.read(cx).model.hifi.open {
                    v.handle_shell_action(ShellAction::ToggleHifiPanel, w, cx);
                }
                v.handle_shell_action(ShellAction::SelectHifiTab(tab), w, cx);
            };
            match view {
                "queue" => v.handle_shell_action(ShellAction::ToggleQueueDrawer, w, cx),
                "signal" => hifi(v, Tab::SignalPath, w, cx),
                "output" => hifi(v, Tab::Output, w, cx),
                "tools" => hifi(v, Tab::Tools, w, cx),
                "playing" => {
                    v.handle_shell_action(ShellAction::ToggleHifiPanel, w, cx);
                    v.set_playing_page_open(true, cx);
                }
                _ => {}
            }
        })?;
        for _ in 0..4 {
            frame(h, cx).await?;
        }
        let from = shown(h, cx)?;
        let started = Instant::now();
        h.update(cx, |v, _, cx| v.step_track(1, cx))?;
        let (stall, changed) = watch(h, started, from, cx).await?;
        runs.push(json!({"view": view, "stallMs": stall, "shownAfterMs": changed}));
    }
    h.update(cx, |v, _, cx| v.set_playing_page_open(false, cx))?;
    Ok(runs)
}

async fn library_rows(h: H, rt: &TwilightRuntime, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx, |v, _, cx| v.navigate_to_page("songs", cx))?;
    for _ in 0..4 {
        frame(h, cx).await?;
    }
    let rows = h.update(cx, |v, _, cx| {
        let source = v.local_pages.read(cx).library_rows.clone().expect("library rows");
        (source.read)(0..3).unwrap().into_iter().map(|(_, t)| t.id).collect::<Vec<_>>()
    })?;
    let from = shown(h, cx)?;
    let picks = rows.iter().filter(|id| Some(*id) != from.as_ref()).cloned().collect::<Vec<_>>();
    let act = |action: LocalPagesAction, cx: &mut AsyncApp| -> anyhow::Result<u128> {
        let started = Instant::now();
        h.update(cx, |v, _, cx| v.handle_local_action(action, cx))?;
        Ok(started.elapsed().as_millis())
    };
    let started = Instant::now();
    let first = act(LocalPagesAction::PlayTrack(picks[0].clone()), cx)?;
    while started.elapsed() < Duration::from_millis(400) {
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
    // The first song is still opening: select a row, then play another one.
    let select = act(
        LocalPagesAction::CatalogRow {
            id: rows[0].clone(),
            index: 0,
            gesture: Gesture::Click { count: 1, control: false, shift: false },
        },
        cx,
    )?;
    let second = act(LocalPagesAction::PlayTrack(picks[1].clone()), cx)?;
    let (stall, _) = watch(h, Instant::now(), from, cx).await?;
    // The second request waits for the first one, then opens its own song.
    let until = Instant::now() + SETTLED * 2;
    let committed = || rt.app().playback().try_snapshot().map(|s| s.clock.track_id);
    while committed().as_ref() != Some(&picks[1]) && Instant::now() < until {
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
    anyhow::ensure!(committed().as_ref() == Some(&picks[1]), "the last clicked song did not win");
    frame(h, cx).await?;
    anyhow::ensure!(shown(h, cx)?.as_ref() == Some(&picks[1]), "the window shows another song");
    Ok(json!({"playMs": first, "selectWhileOpeningMs": select, "playWhileOpeningMs": second, "stallMs": stall}))
}

/// After a failed open the window must return to what the player really holds.
async fn failed_open(h: H, rt: &TwilightRuntime, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let from = shown(h, cx)?;
    let started = Instant::now();
    h.update(cx, |v, _, cx| v.step_track(1, cx))?;
    let (stall, changed) = watch(h, started, from, cx).await?;
    let until = Instant::now() + SETTLED * 2;
    while rt.app().playback().try_snapshot().is_none() && Instant::now() < until {
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
    for _ in 0..4 {
        frame(h, cx).await?;
    }
    let real = rt.app().playback().snapshot();
    let entry = real.window.as_ref().and_then(|w| w.current.as_ref());
    let playing = real.clock.state == PlaybackTransportState::Playing;
    let (id, looks_playing, error) = h.update(cx, |v, _, cx| {
        let m = &v.shell.read(cx).model;
        (m.playback.track_id.clone(), m.playback.is_playing, v.runtime_error.clone())
    })?;
    anyhow::ensure!(id == entry.map(|e| e.track_id.clone()), "the window kept a song the player does not hold");
    anyhow::ensure!(looks_playing == playing, "the window shows playing={looks_playing}, the player has {playing}");
    Ok(json!({"stallMs": stall, "shownAfterMs": changed, "track": id, "playing": playing, "error": error}))
}

fn draw(h: H, cx: &mut AsyncApp) -> anyhow::Result<f64> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.simulate_next_frame(cx);
        w.refresh();
        let started = Instant::now();
        w.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(started.elapsed().as_secs_f64() * 1000.)
    })?
}

/// A song with a new cover changes the accent, which redraws the fluid backdrop's color layer.
async fn fluid_backdrop(h: H, rt: &TwilightRuntime, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<Vec<Value>> {
    rt.app().update_settings(|s| s.now_playing_background = twilight_core::NowPlayingBackground::Fluid)?;
    h.update(cx, |v, _, cx| {
        v.hydrate_appearance_from_runtime(cx);
        v.set_playing_page_open(true, cx);
    })?;
    let mut sizes = Vec::new();
    for (width, height) in [(1920, 1080)] {
        let hwnd = h.update(cx, |_, w, _| crate::capture::extract_window_hwnd(w).unwrap().0 as usize)?;
        cx.background_executor()
            .spawn(async move { super::settings_navigation_probe::size_hidden(hwnd, width, height) })
            .await?;
        for _ in 0..6 {
            frame(h, cx).await?;
        }
        let viewport = h.update(cx, |_, w, _| {
            let s = w.viewport_size();
            [s.width.as_f32(), s.height.as_f32()]
        })?;
        let (mut same, mut changed) = (Vec::new(), Vec::new());
        for color in [0xd9480f, 0x2b8a3e, 0x1864ab, 0x862e9c, 0xe67700] {
            h.update(cx, |v, _, cx| {
                v.playing_music.update(cx, |page, cx| {
                    page.stage.fallback_color = color;
                    cx.notify();
                })
            })?;
            changed.push(draw(h, cx)?);
            same.push(draw(h, cx)?);
        }
        // The canvas below fades between colors in real time. Let it finish so that images from
        // a fast and a slow build are comparable.
        for _ in 0..60 {
            cx.background_executor().timer(Duration::from_millis(50)).await;
            draw(h, cx)?;
        }
        cx.update_window(h.into(), |_, w, _| {
            w.render_to_image()?.save(out.join(format!("fluid-{width}.png")))?;
            Ok::<_, anyhow::Error>(())
        })??;
        let median = |mut v: Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        sizes.push(json!({"viewport": viewport, "sameAccentMs": median(same), "newAccentMs": median(changed)}));
    }
    Ok(sizes)
}

pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new().prefix("profile-").tempdir_in(&out)?.keep();
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = super::builtins_probe::init(&profile, ThemeMode::Light, false, &io)?;
    let done = Arc::new(Mutex::new(None));
    let ret = done.clone();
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
                    o.window_bounds = Some(WindowBounds::Windowed(Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        size(px(1264.), px(727.)),
                    )));
                    cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
                })?;
                for _ in 0..4 {
                    frame(h, cx).await?;
                }
                let fluid = fluid_backdrop(h, &rt, &out, cx).await?;
                h.update(cx, |v, _, cx| v.set_playing_page_open(false, cx))?;
                rt.app().playback().set_input_provider(Some(Arc::new(SlowOpen)))?;
                let next = next_button(h, cx).await?;
                let library = library_rows(h, &rt, cx).await?;
                rt.app().playback().set_input_provider(Some(Arc::new(FailedOpen)))?;
                let failed = failed_open(h, &rt, cx).await?;
                rt.app().playback().set_input_provider(None)?;
                let report = json!({
                    "openingMs": OPENING.as_millis(), "next": next, "library": library, "failed": failed, "fluid": fluid,
                    "hidden": true, "backend": "bridge-pcm", "debugBuild": cfg!(debug_assertions),
                });
                fs::write(out.join("track-switch.json"), serde_json::to_vec_pretty(&report)?)?;
                println!("{}", serde_json::to_string_pretty(&report)?);
                rt.app().playback().pause()?;

                let slow = |v: &Value| v.as_u64().is_none_or(|ms| u128::from(ms) > STALL_LIMIT_MS);
                for run in report["next"].as_array().unwrap() {
                    anyhow::ensure!(!slow(&run["stallMs"]), "the window froze during a switch: {run}");
                    anyhow::ensure!(!slow(&run["shownAfterMs"]), "the new song appeared late: {run}");
                }
                for (name, ms) in report["library"].as_object().unwrap() {
                    anyhow::ensure!(!slow(ms), "the window froze: {name} took {ms} ms");
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(job);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ret.lock().unwrap().take().ok_or_else(|| anyhow::anyhow!("no track switch receipt"))?
}
