//! The mini player's poster form, laid out in a real hidden window.
#![cfg(windows)]

use gpui::{AppContext, QuitMode};
use twilight_ui::audit::NativeUiAudit;
use twilight_windows::{
    LogicalRect, MiniPlayerSettings, MiniPlayerStateSnapshot, MiniPlayerWindow,
};

#[test]
fn long_track_details_do_not_widen_the_poster_mini_player() {
    gpui_platform::application().run(|cx| {
        cx.set_quit_mode(QuitMode::Explicit);
        cx.set_global(NativeUiAudit::default());
        let work = LogicalRect::new(0, 0, 1200, 850);
        let settings = MiniPlayerSettings {
            window_width: 300,
            window_height: 480,
            ..Default::default()
        };
        let state: MiniPlayerStateSnapshot = serde_json::from_value(serde_json::json!({
            "track": {
                "id": "wide",
                "title": "长夜电台 · Northern Observatory — live at the eastern waterfront, second movement",
                "artist": "Sofia Lin / North Pier Chamber Ensemble & the Midnight Broadcasting Orchestra",
                "album": "Collected Broadcasts from the Eastern Waterfront, Volume Two (Remastered Edition)",
            },
            "isPlaying": false, "duration": 200, "currentTime": 20, "queueLength": 12, "queueIndex": 3,
        }))
        .unwrap();
        let mut options = MiniPlayerWindow::window_options(&settings, work);
        options.show = false;
        options.focus = false;
        let mini = cx
            .open_window_sync(options, |_, cx| {
                cx.new(|_| {
                    let mut view = MiniPlayerWindow::new(settings, work, Default::default());
                    view.set_state(state, 0);
                    view
                })
            })
            .unwrap();
        cx.update_window(mini.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        // A failed check aborts the process here; run with `--nocapture` to read it.
        let audit = cx.global::<NativeUiAudit>();
        for id in [
            "mp-artwork",
            "mp-seek",
            "mp-prev",
            "mp-play",
            "mp-next",
            "mp-time-trailing",
        ] {
            for [x, _, width, _] in audit.elements.get(id).unwrap_or_else(|| panic!("no {id}")) {
                assert!(*x >= 0. && x + width <= 300., "{id} spans {x}..{}", x + width);
                if id == "mp-artwork" {
                    let center = x + width * 0.5;
                    assert!((center - 150.).abs() <= 1., "poster cover centered at {center}");
                }
            }
        }
        cx.quit();
    });
}
