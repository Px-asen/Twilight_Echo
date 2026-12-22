//! Twilight Echo GPUI desktop entrypoint (`twilight-echo-gpui`).
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(feature = "full")]
fn main() -> anyhow::Result<()> {
    use gpui::{App, AppContext as _};
    use twilight_app::app_controller::{TwilightDesktopApp, main_window_options};
    use twilight_app::screenshot_tour::{AppLaunchMode, parse_launch_mode_from_args};
    #[cfg(windows)]
    use twilight_win32::app_identity::{WINDOWS_APP_USER_MODEL_ID, set_current_process_aumid};
    use twilight_win32::window_ops::{
        SingleInstanceAcquisition, SingleInstanceLock, SingleInstanceMessage, SingleInstanceServer,
        extract_associated_file_paths, send_single_instance_message,
    };

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let launch_mode = parse_launch_mode_from_args(std::env::args())?;
    let (tour_out_dir, extra_tour) = match launch_mode {
        AppLaunchMode::CheckInstallation { out_dir } => {
            return twilight_app::portable::check(out_dir);
        }
        AppLaunchMode::InteractiveDesktop => {
            twilight_app::portable::configure_preview_profile()?;
            (None, false)
        }
        AppLaunchMode::ScreenshotTour { out_dir } => (Some(out_dir), false),
        AppLaunchMode::ScreenshotTourExtra { out_dir } => (Some(out_dir), true),
    };

    let mut _single_instance_lock: Option<SingleInstanceLock> = None;
    let mut single_instance_server: Option<SingleInstanceServer> = None;
    let mut initial_files = Vec::new();

    if tour_out_dir.is_none() {
        #[cfg(windows)]
        if let Err(error) = set_current_process_aumid(WINDOWS_APP_USER_MODEL_ID) {
            tracing::warn!(%error, "failed to set Windows process AUMID");
        }
        let argv: Vec<String> = std::env::args().collect();
        let cwd = std::env::current_dir().unwrap_or_default();
        match SingleInstanceLock::acquire_for_env() {
            Ok(SingleInstanceAcquisition::Secondary { pipe_name }) => {
                let msg = SingleInstanceMessage {
                    cwd: cwd.to_string_lossy().into_owned(),
                    argv,
                };
                if let Err(error) = send_single_instance_message(&pipe_name, &msg) {
                    tracing::warn!(%error, "failed to forward launch arguments to primary instance");
                }
                return Ok(());
            }
            Ok(SingleInstanceAcquisition::Primary(lock)) => {
                match SingleInstanceServer::start(lock.pipe_name()) {
                    Ok(server) => single_instance_server = Some(server),
                    Err(error) => {
                        tracing::warn!(%error, "failed to start single-instance IPC pipe server");
                    }
                }
                _single_instance_lock = Some(lock);
            }
            Err(error) => {
                tracing::warn!(%error, "failed to acquire single-instance mutex");
            }
        }
        initial_files = extract_associated_file_paths(&argv, &cwd, |p| p.is_file());
    }

    tracing::info!(
        tour_mode = tour_out_dir.is_some(),
        extra_tour,
        associated_files = initial_files.len(),
        "Starting Twilight Echo GPUI desktop binary"
    );

    gpui_platform::application().run(move |cx: &mut App| {
        gpui_tokio::init(cx);
        twilight_app::fonts::register_bundled_fonts(cx).expect("failed to load packaged UI fonts");
        if tour_out_dir.is_none() {
            twilight_app::desktop_session::install_with_launch_args(
                cx,
                initial_files,
                single_instance_server,
            )
            .expect("failed to initialize desktop session");
        } else {
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let opts = main_window_options(cx);
            let tour_dir_clone = tour_out_dir.clone();
            cx.open_window_sync(opts, move |window, cx| {
                cx.new(|cx| {
                    TwilightDesktopApp::new_with_tour_mode(tour_dir_clone, extra_tour, window, cx)
                })
            })
            .expect("failed to open screenshot tour window");
        }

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
        twilight_app::fonts::register_bundled_fonts(cx).expect("failed to load packaged UI fonts");
        let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
        let shell_info = runtime_info.clone();
        cx.open_window_sync(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(twilight_ui::PRODUCT_NAME.into()),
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
