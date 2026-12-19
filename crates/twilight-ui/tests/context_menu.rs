use gpui::{
    Context, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, Window,
    div, point, prelude::*, px, size,
};
use std::{cell::RefCell, rc::Rc, time::Duration};
use twilight_ui::{ContextMenuEntry, ContextMenuOverlay, audit::NativeUiAudit};

struct PlaylistMenu(Rc<RefCell<Option<String>>>);

impl Render for PlaylistMenu {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let selected = self.0.clone();
        let mut entries = vec![ContextMenuEntry::action("create", "New Playlist")];
        entries.extend((1..=40).map(|i| {
            ContextMenuEntry::action(format!("playlist-add:{i}"), format!("Playlist {i}"))
        }));
        let playlists = ContextMenuEntry::Submenu {
            id: "playlists".into(),
            label: "Add to Playlist".into(),
            entries,
        };
        div().size_full().child(
            ContextMenuOverlay::new("menu", vec![playlists])
                .position(point(px(20.), px(290.)))
                .on_select(move |id, _, _| *selected.borrow_mut() = Some(id.to_string())),
        )
    }
}

fn center(cx: &mut VisualTestContext, id: &str) -> Point<Pixels> {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let [x, y, w, h] = cx.global::<NativeUiAudit>().elements[id][0];
        point(px(x + w / 2.), px(y + h / 2.))
    })
}

fn open_menu() -> (VisualTestContext, Rc<RefCell<Option<String>>>) {
    let mut app = TestAppContext::single();
    app.update(|cx| cx.set_global(NativeUiAudit::default()));
    let selected = Rc::<RefCell<Option<String>>>::default();
    let window = app.open_window(size(px(640.), px(320.)), |_, _| {
        PlaylistMenu(selected.clone())
    });
    let mut cx = VisualTestContext::from_window(window.into(), &app);
    let parent = center(&mut cx, "menu-submenu-playlists");
    cx.simulate_click(parent, Default::default());
    assert_eq!(center(&mut cx, "menu-submenu-playlists"), parent);
    (cx, selected)
}

#[test]
fn wheel_reaches_and_selects_the_last_playlist() {
    let (mut cx, selected) = open_menu();
    let parent = center(&mut cx, "menu-submenu-playlists");
    let first = center(&mut cx, "menu-child-0-item-0");
    let last = "menu-child-0-item-40";
    assert!(center(&mut cx, last).y > px(320.));
    cx.simulate_event(ScrollEvent {
        position: first,
        delta: ScrollDelta::Lines(point(0., -100.)),
        ..Default::default()
    });
    for _ in 0..40 {
        cx.cx.dispatcher.advance_clock(Duration::from_millis(16));
        if cx.update(|window, cx| {
            let callbacks = window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
            callbacks == 0
        }) {
            break;
        }
    }
    let target = center(&mut cx, last);
    assert!((px(0.)..px(320.)).contains(&target.y), "{target:?}");
    assert_eq!(center(&mut cx, "menu-submenu-playlists"), parent);
    cx.simulate_click(target, Default::default());
    assert_eq!(selected.borrow().as_deref(), Some("playlist-add:40"));
}

#[test]
fn keyboard_navigation_reveals_wrapped_rows() {
    let (mut cx, selected) = open_menu();
    let first = center(&mut cx, "menu-child-0-item-0");
    cx.simulate_keystrokes("up");
    let last = center(&mut cx, "menu-child-0-item-40");
    assert!((first.y..px(320.)).contains(&last.y));
    cx.simulate_keystrokes("down");
    assert_eq!(center(&mut cx, "menu-child-0-item-0"), first);
    cx.simulate_keystrokes("enter");
    assert_eq!(selected.borrow().as_deref(), Some("create"));
}
