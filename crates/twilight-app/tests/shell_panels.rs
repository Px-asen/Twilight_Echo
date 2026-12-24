//! Panels over the shell stay draggable while the pointer is on top of them.
#![cfg(windows)]

use gpui::{
    AnyWindowHandle, App, AppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, PlatformInput, Point, QuitMode, WindowBounds, point, px, size,
};
use std::sync::{Arc, Mutex};
use twilight_app::app_controller::main_window_options;
use twilight_shell::{
    AppShellView,
    player_bar::{COMPACT_PLAYER_VISUALIZER_HEIGHT_PX, PlayerBarMode},
    view_model::{QueueRowViewModel, ShellAction, ShellActions, ShellViewModel},
};
use twilight_ui::audit::NativeUiAudit;

fn send(window: AnyWindowHandle, event: PlatformInput, cx: &mut App) {
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(event, cx);
    })
    .unwrap();
}
fn moved(window: AnyWindowHandle, position: Point<Pixels>, held: bool, cx: &mut App) {
    let pressed_button = held.then_some(MouseButton::Left);
    send(
        window,
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button,
            ..Default::default()
        }),
        cx,
    );
}
fn pressed(window: AnyWindowHandle, position: Point<Pixels>, cx: &mut App) {
    moved(window, position, false, cx);
    send(
        window,
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
}
fn released(window: AnyWindowHandle, position: Point<Pixels>, cx: &mut App) {
    send(
        window,
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
}
fn draw(window: AnyWindowHandle, cx: &mut App) {
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
}

type Heard = Arc<Mutex<Vec<ShellAction>>>;
/// Opens the shell in a hidden window and returns it with the actions under test that it sends.
fn shell(edit: impl FnOnce(&mut ShellViewModel), cx: &mut App) -> (AnyWindowHandle, Heard) {
    let mut model = ShellViewModel {
        bar_motion_ms: 0,
        ..Default::default()
    };
    (model.window.width, model.window.height) = (1264., 727.);
    model.playback.track_id = Some("local:1".into());
    edit(&mut model);
    let heard = Heard::default();
    let sink = heard.clone();
    let actions = ShellActions::with_handler(move |action| {
        if matches!(
            action,
            ShellAction::SetVolume(_)
                | ShellAction::ResizeHifiPanel(_)
                | ShellAction::QueueAddEntryToPlaylist { .. }
        ) {
            sink.lock().unwrap().push(action.clone());
        }
    });
    let mut options = main_window_options(cx);
    options.show = false;
    options.focus = false;
    options.window_bounds = Some(WindowBounds::Windowed(gpui::Bounds::new(
        point(px(0.), px(0.)),
        size(px(1264.), px(727.)),
    )));
    let window: AnyWindowHandle = cx
        .open_window_sync(options, |_, cx| {
            cx.new(|_| AppShellView::with_model(&Default::default(), model, actions))
        })
        .unwrap()
        .into();
    draw(window, cx);
    draw(window, cx);
    (window, heard)
}

#[test]
fn panels_follow_drags_and_the_compact_spectrum_leaves_the_queue_uncovered() {
    gpui_platform::application().run(|cx| {
        cx.set_quit_mode(QuitMode::Explicit);
        cx.set_global(NativeUiAudit::default());
        // A failed check aborts the process here; run with `--nocapture` to read it.
        let (window, volumes) = shell(|model| model.volume_drawer_open = true, cx);
        let [x, y, width, height] = cx.global::<NativeUiAudit>().elements["volume-track"][0];
        let on_track = |ratio: f32| point(px(x + width / 2.), px(y + height * (1. - ratio)));
        pressed(window, on_track(0.25), cx);
        for ratio in [0.5, 0.75] {
            moved(window, on_track(ratio), true, cx);
            draw(window, cx);
        }
        // Past the end of the track, outside the panel.
        moved(window, point(px(x), px(y - 200.)), true, cx);
        released(window, point(px(x), px(y - 200.)), cx);
        moved(window, on_track(0.5), false, cx);
        assert_eq!(*volumes.lock().unwrap(), [0.25, 0.5, 0.75, 1.].map(ShellAction::SetVolume));

        // The button came up where the window could not see it.
        volumes.lock().unwrap().clear();
        pressed(window, on_track(0.25), cx);
        moved(window, on_track(0.5), false, cx);
        moved(window, on_track(0.75), true, cx);
        released(window, on_track(0.75), cx);
        assert_eq!(*volumes.lock().unwrap(), [ShellAction::SetVolume(0.25)]);

        // Pulling the HiFi panel's left edge inward keeps the pointer over the panel.
        let (window, widths) = shell(
            |model| {
                model.hifi.open = true;
                model.hifi.width_px = 440.;
            },
            cx,
        );
        let right = cx.update_window(window, |_, window, _| window.viewport_size().width);
        let edge = point(right.unwrap() - px(440. - 2.), px(300.));
        pressed(window, edge, cx);
        moved(window, edge + point(px(60.), px(0.)), true, cx);
        released(window, edge + point(px(60.), px(0.)), cx);
        assert_eq!(*widths.lock().unwrap(), [ShellAction::ResizeHifiPanel(380.)]);

        // The compact bar with its spectrum: the queue ends above it, and the playing song can
        // be put in a playlist from the bar.
        let (window, added) = shell(
            |model| {
                model.window.immersive = true;
                model.player_bar_mode = PlayerBarMode::Compact;
                model.compact_visualizer_enabled = true;
                model.queue.open = true;
                model.queue.queue_id = "queue".into();
                model.queue.revision = 3;
                model.queue.total = 40;
                model.queue.selected_entry_id = Some("entry".into());
                model.queue.rows = (0..40)
                    .map(|index| QueueRowViewModel {
                        unavailable: false,
                        index,
                        track_id: format!("local:{index}"),
                        queue_entry_id: format!("entry-{index}"),
                        title: format!("Song {index}"),
                        artist: "Artist".into(),
                        cover_url: None,
                    })
                    .collect();
            },
            cx,
        );
        let bottom = cx
            .update_window(window, |_, window, _| window.viewport_size().height)
            .unwrap()
            .as_f32();
        let [_, y, _, height] = cx.global::<NativeUiAudit>().elements["queue-drawer-panel"][0];
        let spectrum = bottom - COMPACT_PLAYER_VISUALIZER_HEIGHT_PX;
        assert!(y + height <= spectrum, "queue ends at {}, spectrum starts at {spectrum}", y + height);
        let [x, y, width, height] = cx.global::<NativeUiAudit>().elements["pb-add-playlist"][0];
        let button = point(px(x + width / 2.), px(y + height / 2.));
        pressed(window, button, cx);
        released(window, button, cx);
        assert_eq!(
            *added.lock().unwrap(),
            [ShellAction::QueueAddEntryToPlaylist {
                queue_id: "queue".into(),
                revision: 3,
                entry_id: "entry".into(),
            }]
        );
        cx.quit();
    });
}
