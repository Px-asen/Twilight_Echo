//! Deterministic primitive rendering probe paired with scripts/gpui-raster-reference.cjs.
use gpui::prelude::*;
use gpui::{
    App, AppContext, Bounds, Context, FontWeight, Render, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, div, linear_color_stop,
    linear_gradient, point, px, rgb, rgba, size,
};

struct RasterProbe;
impl Render for RasterProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .bg(rgb(0x17181a))
            .font_family("Segoe UI")
            .text_color(rgb(0xf5f5f5))
            .child(
                div()
                    .absolute()
                    .left(px(32.0))
                    .top(px(32.0))
                    .w(px(576.0))
                    .h(px(40.0))
                    .text_size(px(24.0))
                    .line_height(px(40.0))
                    .font_weight(FontWeight::NORMAL)
                    .child("Twilight Echo · Native rendering"),
            )
            .child(
                div()
                    .absolute()
                    .left(px(32.0))
                    .top(px(88.0))
                    .w(px(576.0))
                    .h(px(32.0))
                    .font_family("Microsoft YaHei UI")
                    .text_size(px(18.0))
                    .line_height(px(32.0))
                    .child("音乐库 · 播放列表 · 声音与输出"),
            )
            .child(
                div()
                    .absolute()
                    .left(px(32.0))
                    .top(px(152.0))
                    .w(px(260.0))
                    .h(px(104.0))
                    .rounded(px(16.0))
                    .bg(rgb(0x24262a))
                    .border_1()
                    .border_color(rgb(0x41434a)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(320.0))
                    .top(px(152.0))
                    .w(px(288.0))
                    .h(px(104.0))
                    .rounded(px(16.0))
                    .bg(linear_gradient(
                        90.0,
                        linear_color_stop(rgb(0x1d3459), 0.0),
                        linear_color_stop(rgb(0x574275), 1.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(32.0))
                    .top(px(296.0))
                    .w(px(160.0))
                    .h(px(48.0))
                    .rounded(px(24.0))
                    .bg(rgb(0x2563eb))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(14.0))
                    .line_height(px(20.0))
                    .child("Play / Pause"),
            )
            .child(
                div()
                    .absolute()
                    .left(px(232.0))
                    .top(px(296.0))
                    .w(px(376.0))
                    .h(px(48.0))
                    .rounded(px(12.0))
                    .bg(rgb(0x25272b))
                    .shadow(vec![gpui::BoxShadow {
                        color: rgba(0x00000066).into(),
                        offset: point(px(0.0), px(6.0)),
                        blur_radius: px(16.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }]),
            )
            .child(
                div()
                    .absolute()
                    .left(px(32.0))
                    .top(px(392.0))
                    .w(px(576.0))
                    .h(px(1.0))
                    .bg(rgb(0x41434a)),
            )
    }
}
fn main() {
    let report = std::env::var_os("TWILIGHT_RASTER_REPORT").map(std::path::PathBuf::from);
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(640.0), px(480.0)), cx);
        cx.open_window_sync(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("GPUI Raster Probe".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_background: WindowBackgroundAppearance::Opaque,
                is_resizable: false,
                focus: report.is_none(),
                ..Default::default()
            },
            move |window, cx| {
                if let Some(report) = report {
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |window, _| {
                            #[cfg(target_os = "windows")]
                            if let Some(hwnd) = twilight_app::capture::extract_window_hwnd(window) {
                                let value = serde_json::json!({
                                    "pid": std::process::id(), "hwnd": (hwnd.0 as isize).to_string(),
                                    "scale": window.scale_factor(), "fixture": "native-primitives-v1",
                                    "width": 640, "height": 480,
                                });
                                std::fs::write(report, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
                            }
                        });
                    });
                }
                cx.new(|_| RasterProbe)
            },
        )
        .expect("open raster probe");
    });
}
