#[cfg(any(target_os = "linux", target_os = "windows"))]
mod desktop {
    use anyhow::Context as _;
    use gpui::{
        App, Bounds, Context, Render, Window, WindowBounds, WindowOptions, div, prelude::*, px,
        rgb, size,
    };
    use std::{cell::RefCell, rc::Rc};

    struct SmokeView;

    impl Render for SmokeView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().bg(rgb(0x505050))
        }
    }

    pub fn run() -> anyhow::Result<()> {
        #[cfg(target_os = "linux")]
        let expected_compositor =
            std::env::var("GPUI_SMOKE_COMPOSITOR").context("Reading GPUI_SMOKE_COMPOSITOR")?;

        let outcome = Rc::new(RefCell::new(None));
        gpui_platform::application()
            .with_quit_mode(gpui::QuitMode::LastWindowClosed)
            .run({
                let outcome = outcome.clone();
                move |cx: &mut App| {
                    #[cfg(target_os = "linux")]
                    if cx.compositor_name() != expected_compositor {
                        *outcome.borrow_mut() = Some(Err(anyhow::anyhow!(
                            "Expected {expected_compositor}, got {}",
                            cx.compositor_name()
                        )));
                        // Calloop resets its stop signal when the event loop starts.
                        cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
                        return;
                    }

                    let bounds = Bounds::centered(None, size(px(320.), px(240.)), cx);
                    let frame_outcome = outcome.clone();
                    let opening = cx.open_window(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(bounds)),
                            ..Default::default()
                        },
                        move |window, cx| {
                            window.on_next_frame(move |window, _| {
                                // Callbacks run before presentation, so leave the first frame open.
                                window.on_next_frame(move |window, _| {
                                    *frame_outcome.borrow_mut() = Some(Ok(()));
                                    window.remove_window();
                                });
                            });
                            cx.new(|_| SmokeView)
                        },
                    );
                    cx.spawn(async move |cx| {
                        if let Err(error) = opening.await.context("Failed to open the GPUI window")
                        {
                            *outcome.borrow_mut() = Some(Err(error));
                            cx.update(|cx| cx.quit());
                        }
                    })
                    .detach();
                }
            });

        outcome
            .borrow_mut()
            .take()
            .context("GPUI exited before reaching the second window frame")??;
        println!("GPUI reached the second frame and quit after closing the window");
        Ok(())
    }
}

fn main() -> anyhow::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    return desktop::run();

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    anyhow::bail!("This smoke example requires Linux or Windows")
}
