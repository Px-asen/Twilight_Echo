//! Dragging the mini player and desktop lyrics as real, hidden Win32 windows.
#![cfg(windows)]

use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, Point, QuitMode, point, px,
};
use std::{sync::mpsc, time::Duration};
use twilight_windows::{
    DesktopLyricsSettingsV3, DesktopLyricsWindow, LogicalRect, MiniPlayerSettings, MiniPlayerWindow,
};

fn work_area(cx: &App) -> LogicalRect {
    let area = cx.primary_display().unwrap().visible_bounds();
    LogicalRect::new(
        area.origin.x.as_f32().round() as i32,
        area.origin.y.as_f32().round() as i32,
        area.size.width.as_f32().round() as i32,
        area.size.height.as_f32().round() as i32,
    )
}

fn draw(window: AnyWindowHandle, cx: &mut AsyncApp) {
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
}

/// Sends the pointer by `(dx, dy)` in one step, far enough to leave the window behind.
async fn drag(window: AnyWindowHandle, dx: f32, dy: f32, cx: &mut AsyncApp) -> (i32, i32) {
    let at = point(px(5.), px(5.));
    let send = |event: PlatformInput, cx: &mut AsyncApp| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .unwrap()
    };
    let moved = |position: Point<gpui::Pixels>, pressed_button| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button,
            ..Default::default()
        })
    };
    draw(window, cx);
    send(moved(at, None), cx);
    send(
        PlatformInput::MouseDown(MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    let to = at + point(px(dx), px(dy));
    send(moved(to, Some(MouseButton::Left)), cx);
    cx.background_executor()
        .timer(Duration::from_millis(80))
        .await;
    // The window has caught up, so the same pointer is over the grabbed spot again.
    let origin = |cx: &mut AsyncApp| {
        cx.update_window(window, |_, window, _| {
            let origin = window.bounds().origin;
            (
                origin.x.as_f32().round() as i32,
                origin.y.as_f32().round() as i32,
            )
        })
        .unwrap()
    };
    let followed = origin(cx);
    draw(window, cx);
    send(
        PlatformInput::MouseUp(MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    cx.background_executor()
        .timer(Duration::from_millis(80))
        .await;
    assert_eq!(
        origin(cx),
        followed,
        "releasing the button moved the window"
    );
    followed
}

async fn check(cx: &mut AsyncApp) {
    let work = cx.update(|cx| work_area(cx));
    let settings = MiniPlayerSettings {
        window_x: work.x + 100,
        window_y: work.y + 60,
        window_width: 300,
        window_height: 480,
        ..Default::default()
    };
    let mini = cx
        .update(|cx| {
            let mut options = MiniPlayerWindow::window_options(&settings, work);
            options.show = false;
            options.focus = false;
            cx.open_window_sync(options, |_, cx| {
                cx.new(|_| MiniPlayerWindow::new(settings, work, Default::default()))
            })
        })
        .unwrap();
    let start = (work.x + 100, work.y + 60);
    assert_eq!(
        drag(mini.into(), 420., 30., cx).await,
        (start.0 + 420, start.1 + 30)
    );
    let corner = (work.x + work.width - 300, work.y + work.height - 480);
    assert_eq!(drag(mini.into(), 5000., 5000., cx).await, corner);
    mini.update(cx, |view, window, _| {
        assert_eq!((view.settings.window_x, view.settings.window_y), corner);
        assert!(view.settings.window_display.is_some());
        window.remove_window();
    })
    .unwrap();

    let settings = DesktopLyricsSettingsV3 {
        window_x: work.x + 20,
        window_y: work.y + 60,
        window_width: 480,
        window_height: 140,
        ..Default::default()
    };
    let lyrics = cx
        .update(|cx| {
            let mut options = DesktopLyricsWindow::window_options(&settings, work, work);
            options.show = false;
            options.focus = false;
            cx.open_window_sync(options, |_, cx| {
                cx.new(|_| DesktopLyricsWindow::new(settings, work, work, Default::default()))
            })
        })
        .unwrap();
    let start = (work.x + 20, work.y + 60);
    assert_eq!(
        drag(lyrics.into(), 510., 200., cx).await,
        (start.0 + 510, start.1 + 200)
    );
    let corner = (work.x, work.y);
    assert_eq!(drag(lyrics.into(), -5000., -5000., cx).await, corner);
    lyrics
        .update(cx, |view, window, _| {
            assert_eq!((view.settings.window_x, view.settings.window_y), corner);
            assert!(view.settings.window_display.is_some());
            window.remove_window();
        })
        .unwrap();
}

#[test]
fn companion_windows_follow_a_pointer_that_outruns_them() {
    let (done, result) = mpsc::channel();
    gpui_platform::application().run(move |cx| {
        cx.set_quit_mode(QuitMode::Explicit);
        cx.spawn(async move |cx| {
            // A failed check aborts the process here; run with `--nocapture` to read it.
            check(cx).await;
            done.send(()).unwrap();
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result.try_recv().expect("the checks ran to the end");
}
