//! An ordinary playback tick must not relayout the caption or lose native hit tests.
#![cfg(feature = "visual-tests")]

use gpui::{AppContext, TestAppContext, WindowControlArea};
use twilight_shell::AppShellView;
use twilight_ui::{ActiveThemeState, audit::NativeUiAudit, native_style_scope::profile};

#[gpui::test]
fn playback_reuses_caption_and_state_changes_render_immediately(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(ActiveThemeState::default());
        cx.set_global(NativeUiAudit::default());
    });
    let h = cx.add_window(|_, _| {
        let mut shell = AppShellView::new(&twilight_core::CoreRuntimeInfo::default());
        shell.model.window.has_player_bar = false;
        shell.model.bar_motion_ms = 0;
        shell
    });
    let mut samples = Vec::new();
    for tick in 0..8 {
        h.update(cx, |shell, _, cx| {
            shell.model.playback.position_sec = tick as f64;
            shell.model.window.close_only = tick >= 6;
            cx.notify();
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, cx| {
            cx.global_mut::<NativeUiAudit>().elements.clear();
            // add_window may have warmed the cache. Measure a forced full pass
            // with exactly the same controls as the subsequent playback ticks.
            if tick == 0 {
                w.refresh();
            }
            profile::begin();
            w.draw(cx).clear(cx);
            samples.push(profile::finish().unwrap().computations);
            let controls = w.test_window_controls();
            assert!(controls.contains(&WindowControlArea::Drag));
            if cfg!(target_os = "macos") {
                // macOS keeps its native traffic lights; the caption never draws custom controls.
                assert!(!controls.contains(&WindowControlArea::Close));
                assert!(!controls.contains(&WindowControlArea::Min));
                let rendered = cx
                    .global::<NativeUiAudit>()
                    .elements
                    .contains_key("tb-notifications");
                if tick == 0 {
                    assert!(rendered, "stale caption on tick {tick}");
                }
                if (2..6).contains(&tick) {
                    assert!(!rendered, "caption rebuilt on tick {tick}");
                }
            } else {
                assert!(controls.contains(&WindowControlArea::Close));
                assert_eq!(controls.contains(&WindowControlArea::Min), tick < 6);
                let rendered = cx
                    .global::<NativeUiAudit>()
                    .elements
                    .contains_key("tb-close");
                if tick == 0 || tick == 6 {
                    assert!(rendered, "stale caption on tick {tick}");
                }
                if (2..6).contains(&tick) {
                    assert!(!rendered, "caption rebuilt on tick {tick}");
                }
            }
        })
        .unwrap();
    }
    eprintln!("shell style computations: {samples:?}");
    assert!(samples[2..6].iter().all(|&n| n < samples[0]));
}
