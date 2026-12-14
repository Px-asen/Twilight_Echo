#![cfg(windows)]

use gpui::{AppContext, Empty, QuitMode};
use twilight_app::capture::ensure_frameless_popup;
use twilight_windows::{DesktopLyricsWindow, LogicalRect, MiniPlayerWindow};

#[test]
fn companion_popups_open_without_a_native_frame_at_the_requested_size() {
    gpui_platform::application().run(|cx| {
        cx.set_quit_mode(QuitMode::Explicit);
        let bounds = cx.primary_display().unwrap().visible_bounds();
        let work = LogicalRect::new(
            bounds.origin.x.as_f32() as i32,
            bounds.origin.y.as_f32() as i32,
            bounds.size.width.as_f32() as i32,
            bounds.size.height.as_f32() as i32,
        );
        let lyrics = DesktopLyricsWindow::window_options(&Default::default(), work, work);
        let mini = MiniPlayerWindow::window_options(&Default::default(), work);
        for (name, mut options) in [("desktop lyrics", lyrics), ("mini player", mini)] {
            options.show = false;
            options.focus = false;
            let requested = options.window_bounds.unwrap().get_bounds().size;
            // Inspect the HWND before a view can correct its size via SetWindowPos.
            let handle = cx
                .open_window_sync(options, |_, cx| cx.new(|_| Empty))
                .unwrap();
            handle
                .update(cx, |_, window, _| {
                    let actual = ensure_frameless_popup(window).expect(name);
                    assert_eq!(
                        actual,
                        requested.to_device_pixels(window.scale_factor()),
                        "{name}"
                    );
                    window.remove_window();
                })
                .unwrap();
        }
        cx.quit();
    });
}
