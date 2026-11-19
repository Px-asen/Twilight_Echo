//! Twilight Echo GPUI desktop entrypoint (`twilight-echo-gpui`).

#[cfg(feature = "full")]
fn main() -> anyhow::Result<()> {
    use gpui::{App, AppContext as _};
    use twilight_app::app_controller::{TwilightDesktopApp, main_window_options};
    use twilight_app::screenshot_tour::{AppLaunchMode, parse_launch_mode_from_args};

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let launch_mode = parse_launch_mode_from_args(std::env::args())?;
    let (tour_out_dir, extra_tour) = match launch_mode {
        AppLaunchMode::InteractiveDesktop => (None, false),
        AppLaunchMode::ScreenshotTour { out_dir } => (Some(out_dir), false),
        AppLaunchMode::ScreenshotTourExtra { out_dir } => (Some(out_dir), true),
    };

    tracing::info!(
        tour_mode = tour_out_dir.is_some(),
        extra_tour,
        "Starting Twilight Echo GPUI desktop binary"
    );

    gpui_platform::application().run(move |cx: &mut App| {
        gpui_tokio::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let opts = main_window_options(cx);
        let tour_dir_clone = tour_out_dir.clone();
        cx.open_window(opts, move |window, cx| {
            cx.new(|cx| {
                TwilightDesktopApp::new_with_tour_mode(tour_dir_clone, extra_tour, window, cx)
            })
        })
        .expect("failed to open primary Twilight Echo GPUI window");

        cx.activate(true);
    });

    Ok(())
}

#[cfg(not(feature = "full"))]
fn main() {
    use gpui::{
        App, AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
    };
    use twilight_core::CoreRuntimeInfo;
    use twilight_shell::AppShellView;

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let runtime_info = CoreRuntimeInfo::default();
    gpui_platform::application().run(move |cx: &mut App| {
        gpui_tokio::init(cx);
        let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
        let shell_info = runtime_info.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Twilight Echo".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                ..Default::default()
            },
            move |_, cx| cx.new(|_| AppShellView::new(&shell_info)),
        )
        .expect("failed to open primary Twilight Echo GPUI window");
        cx.activate(true);
    });
}
