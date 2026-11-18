//! Twilight Echo GPUI desktop entrypoint (`twilight-echo-gpui`).

use gpui::{App, AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use twilight_core::CoreRuntimeInfo;
#[cfg(feature = "full")]
use twilight_pages::{NavigationRoute, build_default_shell};
#[cfg(not(feature = "full"))]
use twilight_shell::AppShellView;

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let runtime_info = CoreRuntimeInfo::default();
    #[cfg(feature = "full")]
    {
        let initial_route = NavigationRoute::default();
        let _win32_cfg = twilight_windows::default_companion_win32_config(&runtime_info);
        tracing::info!(
            app_version = runtime_info.app_version,
            tae_version = runtime_info.audio_engine_version,
            route = %initial_route.title(),
            "Starting Twilight Echo GPUI"
        );
    }
    #[cfg(not(feature = "full"))]
    {
        tracing::info!(
            app_version = runtime_info.app_version,
            tae_version = runtime_info.audio_engine_version,
            "Starting Twilight Echo GPUI (preview minimal shell)"
        );
    }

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
            move |_, cx| {
                #[cfg(feature = "full")]
                {
                    cx.new(|_| build_default_shell(&shell_info))
                }
                #[cfg(not(feature = "full"))]
                {
                    cx.new(|_| AppShellView::new(&shell_info))
                }
            },
        )
        .expect("failed to open primary Twilight Echo GPUI window");

        cx.activate(true);
    });
}
