//! Interactive test with no player, profile or audio device. Exits after one minute.
//! Pass `vertical` to lay the lyrics out in columns.
use gpui::{AppContext, QuitMode};
use std::sync::Arc;
use twilight_windows::*;

fn main() {
    gpui_platform::application().run(|cx| {
        cx.set_quit_mode(QuitMode::Explicit);
        twilight_app::fonts::register_bundled_fonts(cx).unwrap();
        twilight_ui::ActiveThemeState::init_global(cx);
        let screen = cx.primary_display().unwrap().visible_bounds();
        let area = LogicalRect::new(
            screen.left().as_f32() as i32,
            screen.top().as_f32() as i32,
            screen.size.width.as_f32() as i32,
            screen.size.height.as_f32() as i32,
        );
        let mut settings = DesktopLyricsSettingsV3 {
            enabled: true,
            locked: true,
            ..Default::default()
        };
        if std::env::args().any(|arg| arg == "vertical") {
            settings.writing_mode = DesktopLyricsWritingMode::Vertical;
            settings.window_width = 260;
            settings.window_height = 640;
        }
        cx.open_window_sync(
            DesktopLyricsWindow::window_options(&settings, area, area),
            |w, cx| {
                w.set_window_title("Twilight Echo Lyrics");
                cx.new(|_| {
                    let mut view = DesktopLyricsWindow::new(
                        settings,
                        area,
                        area,
                        DesktopLyricsCallbacks {
                            on_settings_patch: Some(Arc::new(|s| {
                                println!(
                                    "lyrics locked={} at {},{}",
                                    s.locked, s.window_x, s.window_y
                                )
                            })),
                            ..Default::default()
                        },
                    );
                    view.set_session(DesktopLyricsSession {
                        session_id: "overlay".into(),
                        status: DesktopLyricsStatus::Ready,
                        track: Some(DesktopLyricsTrackSummary {
                            id: "demo".into(),
                            title: "晚风".into(),
                            artist: "Twilight Echo".into(),
                        }),
                        lines: vec![DesktopLyricsLine {
                            id: "1".into(),
                            start_ms: Some(0),
                            end_ms: Some(60_000),
                            text: "晚风落在窗边".into(),
                            translation: None,
                            romanization: None,
                            words: vec![],
                        }],
                        ..Default::default()
                    });
                    view
                })
            },
        )
        .unwrap();
        let mini = MiniPlayerSettings {
            window_x: area.x + 100,
            window_y: area.y + 240,
            ..Default::default()
        };
        cx.open_window_sync(MiniPlayerWindow::window_options(&mini, area), |w, cx| {
            w.set_window_title("Twilight Echo Mini");
            cx.new(|_| {
                MiniPlayerWindow::new(
                    mini,
                    area,
                    MiniPlayerCallbacks {
                        on_bounds_changed: Some(Arc::new(|b| println!("mini bounds={b:?}"))),
                        ..Default::default()
                    },
                )
            })
        })
        .unwrap();
        let island = DynamicIslandConfig::default();
        cx.open_window_sync(
            DynamicIslandWindow::window_options(&island, area),
            |w, cx| {
                w.set_window_title("Twilight Echo Island");
                cx.new(|_| DynamicIslandWindow::new(island, area, Default::default()))
            },
        )
        .unwrap();
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(60))
                .await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
