//! Capture the real playing view under controlled reader results, without a core,
//! a profile or a failure switch in the player. Usage: playing_reader_states OUT.
#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use gpui::App;
    use gpui::prelude::*;
    use std::{
        path::PathBuf,
        sync::{Arc, Mutex},
        time::Duration,
    };
    use twilight_pages::playing_music::{
        PlayingMusicView, PlayingMusicViewModel, stage::LyricReadState,
    };
    let mut args = std::env::args_os().skip(1);
    let out = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("expected output directory"))?,
    );
    std::fs::create_dir_all(&out)?;
    let outcome = Arc::new(Mutex::new(None));
    let result = outcome.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        twilight_app::fonts::register_bundled_fonts(cx).expect("bundled fonts");
        let options = twilight_app::app_controller::main_window_options(cx);
        cx.open_window_sync(options, move |window, cx| {
            cx.new(|cx: &mut gpui::Context<PlayingMusicView>| {
                let mut page = PlayingMusicView::new(
                    PlayingMusicViewModel {
                        track_title: "Night Bloom".into(),
                        track_album: "Night Garden".into(),
                        track_artist: "Echo Quartet".into(),
                        duration_sec: 40.,
                        cover_url: None,
                        ..Default::default()
                    },
                    Default::default(),
                );
                page.stage.material_loader = Some(Arc::new(twilight_app::playing_material::render));
                page.stage.backdrop = twilight_core::NowPlayingBackground::Solid;
                page.stage.lyrics = LyricReadState::Loading;
                cx.spawn_in(window, async move |weak, cx| {
                    let run = async {
                        for (name, state) in [
                            ("loading", LyricReadState::Loading),
                            (
                                "failed",
                                LyricReadState::Failed("reader unavailable".into()),
                            ),
                            ("empty", LyricReadState::Ready),
                        ] {
                            let hwnd = weak
                                .update_in(cx, |view, window, cx| {
                                    view.stage.lyrics = state;
                                    cx.notify();
                                    twilight_app::capture::extract_window_hwnd(window)
                                        .map(|h| h.0 as isize)
                                })?
                                .ok_or_else(|| anyhow::anyhow!("no native window"))?;
                            cx.background_executor()
                                .timer(Duration::from_millis(550))
                                .await;
                            let file = out.join(format!("{name}.png"));
                            let stats = cx
                                .background_executor()
                                .spawn(async move {
                                    twilight_app::capture::capture_hwnd_raw_to_png(hwnd, &file)
                                })
                                .await?;
                            anyhow::ensure!(stats.non_black_pixels > 0, "empty {name} frame");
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
