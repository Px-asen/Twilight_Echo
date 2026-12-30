use super::*;
use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
use std::{cell::RefCell, rc::Rc};
use twilight_theme::ThemeMode;

#[test]
fn stays_in_work_area() {
    for (x, y, width, height) in [
        (0., 0., 1920., 1040.),
        (-900., -100., 900., 540.),
        (10., 10., 700., 380.),
    ] {
        let work = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
        let bounds = panel_bounds(work);
        assert!(bounds.top() >= work.top() && bounds.left() >= work.left());
        assert_eq!(bounds.bottom_right(), work.bottom_right());
    }
}

#[test]
#[ignore = "requires a Windows graphics session; run alone with --ignored"]
fn tray_interactions() {
    gpui_platform::application().run(|cx| {
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        let mut theme = ActiveThemeState::default();
        theme.set_mode(ThemeMode::Light, false);
        cx.set_global(theme);
        let events = Rc::new(RefCell::new(Vec::new()));
        let log = events.clone();
        let mut menu = TrayMenuState {
            track_title: Some("为什么这个世界这么安静，连风也停了".into()),
            favorite_available: true,
            ..Default::default()
        };
        let mut opts = window_options(cx.primary_display().unwrap().as_ref());
        opts.show = false;
        opts.focus = false;
        let h = cx
            .open_window_sync(opts, |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    w.focus(&focus, cx);
                    Panel {
                        focus,
                        dispatch: Box::new(move |cmd, _| log.borrow_mut().push(cmd)),
                        menu: menu.clone(),
                        modes: false,
                        volume: 0.62,
                        dragging: false,
                    }
                })
            })
            .unwrap();
        let frame = |name: &str, cx: &mut App| {
            cx.update_window(h.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
                if !name.is_empty()
                    && let Some(dir) = std::env::var_os("TWILIGHT_TRAY_SHOTS")
                {
                    w.render_to_image()
                        .unwrap()
                        .save(std::path::Path::new(&dir).join(format!("{name}.png")))
                        .unwrap();
                }
            })
            .unwrap();
        };
        let click = |x, y, cx: &mut App| {
            let position = point(px(x), px(y));
            let button = MouseButton::Left;
            cx.update_window(h.into(), |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    cx,
                );
                w.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                w.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            })
            .unwrap();
            if h.read(cx).is_ok() {
                frame("", cx);
            }
        };
        frame("light", cx);
        for x in [35., 82., 130., 177.] {
            click(x, 74., cx);
        }
        assert_eq!(
            *events.borrow(),
            [
                TrayEvent::Previous,
                TrayEvent::TogglePlay,
                TrayEvent::Next,
                TrayEvent::ToggleFavorite
            ]
            .map(Command::Menu)
        );
        click(94., 120., cx);
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_keystroke(
                gpui::Keystroke {
                    key: "escape".into(),
                    ..Default::default()
                },
                cx,
            );
        })
        .unwrap();
        assert!(!h.read(cx).unwrap().modes);
        frame("", cx);
        click(94., 120., cx);
        frame("modes", cx);
        assert!(h.read(cx).unwrap().modes);
        click(99., 298., cx);
        assert_eq!(
            events.borrow().last(),
            Some(&Command::Menu(TrayEvent::SetPlayMode(
                TrayPlayMode::Shuffle
            )))
        );
        click(110., 148., cx);
        assert!(matches!(events.borrow().last(),Some(Command::Volume(v)) if *v>0. && *v<1.));
        menu.is_playing = true;
        menu.favorite_liked = true;
        menu.desktop_lyrics_enabled = true;
        menu.play_mode = TrayPlayMode::Shuffle;
        menu.track_title = Some("海边的夜晚".into());
        cx.global_mut::<ActiveThemeState>()
            .set_mode(ThemeMode::Dark, false);
        h.update(cx, |panel, _, cx| panel.sync(&menu, 0.42, cx))
            .unwrap();
        frame("dark", cx);
        click(181., 264., cx);
        assert_eq!(
            events.borrow().last(),
            Some(&Command::Menu(TrayEvent::ToggleDesktopLyricsLock))
        );
        click(105., 264., cx);
        assert_eq!(
            events.borrow().last(),
            Some(&Command::Menu(TrayEvent::ToggleDesktopLyrics))
        );
        h.update(cx, |panel, _, cx| {
            panel.sync(&TrayMenuState::default(), 0., cx)
        })
        .unwrap();
        frame("empty", cx);
        events.borrow_mut().clear();
        for x in [35., 82., 130., 177.] {
            click(x, 74., cx);
        }
        assert!(events.borrow().is_empty());
        click(80., 306., cx);
        assert_eq!(
            events.borrow().last(),
            Some(&Command::Menu(TrayEvent::OpenSettings))
        );
        assert!(h.read(cx).is_err());
        cx.quit();
    });
}
