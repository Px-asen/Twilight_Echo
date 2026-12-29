//! An ordinary playback tick must not relayout the caption or lose native hit tests.
#![cfg(feature = "visual-tests")]

use gpui::{AppContext, TestAppContext, WindowControlArea, px, size};
use twilight_shell::AppShellView;
use twilight_ui::{
    ActiveThemeState,
    audit::NativeUiAudit,
    native_style_scope::{NativeStyleAudit, profile},
};

#[gpui::test]
fn shell_snapshots_follow_window_source_and_backdrop(cx: &mut TestAppContext) {
    use std::sync::Arc;
    use twilight_gpu_fx::WallpaperImageBitmap;

    cx.update(|cx| cx.set_global(ActiveThemeState::default()));
    let first = cx.add_window(|_, _| AppShellView::new(&Default::default()));
    let second = cx.add_window(|_, _| AppShellView::new(&Default::default()));
    let mut bitmap = WallpaperImageBitmap {
        cache_key: "wallpaper".into(),
        width: 1,
        height: 1,
        rgba_pixels: Arc::from([10, 20, 30, 255]),
    };
    let snapshot = |w: &gpui::Window, cx: &mut gpui::App, page: &str, image: &WallpaperImageBitmap| {
        ActiveThemeState::shell_theme(w, None, page, None, Some("wall"), Some(image), cx).unwrap()
    };
    let original = cx.update_window(first.into(), |_, w, cx| {
        let a = snapshot(w, cx, "local", &bitmap);
        let generation = ActiveThemeState::window_theme_generation(w, cx).unwrap();
        assert!(Arc::ptr_eq(&a, &snapshot(w, cx, "local", &bitmap)));
        assert_eq!(ActiveThemeState::window_theme_generation(w, cx), Some(generation));
        assert!(std::ptr::eq(a.as_ref(), ActiveThemeState::for_window(w, cx).unwrap()));
        a
    }).unwrap();
    cx.update_window(second.into(), |_, w, cx| {
        assert!(!Arc::ptr_eq(&original, &snapshot(w, cx, "local", &bitmap)));
    }).unwrap();
    cx.update_window(first.into(), |_, w, cx| {
        assert!(Arc::ptr_eq(&original, &snapshot(w, cx, "local", &bitmap)));
        bitmap.rgba_pixels = Arc::from([200, 210, 220, 255]);
        let refreshed = snapshot(w, cx, "local", &bitmap);
        assert!(!Arc::ptr_eq(&original, &refreshed));
        let player = snapshot(w, cx, "player", &bitmap);
        assert!(!Arc::ptr_eq(&refreshed, &player));
        let mut preview = ActiveThemeState::default();
        preview.font_family = "preview".into();
        let overridden = ActiveThemeState::shell_theme(
            w, Some(&preview), "player", None, Some("wall"), Some(&bitmap), cx,
        ).unwrap();
        assert_eq!(overridden.font_family, "preview");
        assert_eq!(snapshot(w, cx, "player", &bitmap).font_family, player.font_family);
    }).unwrap();
}

#[gpui::test]
fn playback_reuses_caption_and_state_changes_render_immediately(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(ActiveThemeState::default());
        // NativeUiAudit explicitly needs fresh bounds and disables caption caching.
        // Observe the root's actual layout without enabling that mode.
        cx.set_global(NativeStyleAudit::default());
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
            cx.global::<NativeStyleAudit>().0.lock().clear();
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
            let styles = cx.global::<NativeStyleAudit>().0.lock();
            let root = styles.keys().find(|key| key.starts_with("title-bar."));
            if tick == 0 || tick == 6 {
                let classes = root.expect("caption must reflect changed inputs immediately");
                assert_eq!(classes.contains("title-bar-close-only"), tick == 6);
            }
            if (2..6).contains(&tick) {
                assert!(root.is_none(), "caption rebuilt on tick {tick}");
            }
            if cfg!(target_os = "macos") {
                // macOS keeps its native traffic lights; the caption never draws custom controls.
                assert!(!controls.contains(&WindowControlArea::Close));
                assert!(!controls.contains(&WindowControlArea::Min));
            } else {
                assert!(controls.contains(&WindowControlArea::Close));
                assert_eq!(controls.contains(&WindowControlArea::Min), tick < 6);
            }
        })
        .unwrap();
    }
    eprintln!("shell style computations: {samples:?}");
    assert!(samples[2..6].iter().all(|&n| n < samples[0]));
}

#[gpui::test]
fn caption_bounds_are_fresh_on_every_audited_playback_tick(cx: &mut TestAppContext) {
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
    let control = if cfg!(target_os = "macos") {
        "tb-notifications"
    } else {
        "tb-close"
    };
    for tick in 0..4 {
        h.update(cx, |shell, _, cx| {
            shell.model.playback.position_sec = tick as f64;
            cx.notify();
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, cx| {
            cx.global_mut::<NativeUiAudit>().elements.clear();
            w.draw(cx).clear(cx);
            assert!(cx.global::<NativeUiAudit>().elements.contains_key(control));
        })
        .unwrap();
    }
}

#[gpui::test]
fn native_caption_ink_reaches_icons_without_recascading(cx: &mut TestAppContext) {
    use gpui::{Hsla, Render, Window, div, prelude::*, rgb};
    use std::{cell::Cell, rc::Rc, sync::Arc};
    use twilight_theme::native_style::{Element as Node, NativeStylesheet};
    use twilight_ui::native_style_scope::{StyleContext, scope};

    struct Button {
        ink: Hsla,
        observed: Rc<Cell<Option<Hsla>>>,
        sheet: Arc<NativeStylesheet>,
    }
    impl Render for Button {
        fn render(&mut self, w: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            let doc = StyleContext::document(self.sheet.clone(), Default::default(), &Default::default())
                .with_native_color_inheritance()
                .reuse_component_styles(false, w, cx);
            let observed = self.observed.clone();
            let icon = scope(div(), Node::new("span", &["title-bar-icon"]))
                .resolve_style(move |element, _, w, _| {
                    observed.set(Some(w.text_style().color));
                    element
                });
            let ink = self.ink;
            scope(div().child(icon), Node::new("button", &["settings-btn"]))
                .document(doc)
                .resolve_style(move |element, _, _, _| element.text_color(ink))
                .inherit_presented_color()
        }
    }

    let observed = Rc::new(Cell::new(None));
    let h = cx.add_window(|_, _| Button {
        ink: rgb(0x123456).into(),
        observed: observed.clone(),
        sheet: Arc::new(NativeStylesheet::shell_baseline().unwrap()),
    });
    for ink in [rgb(0x123456).into(), rgb(0x654321).into()] {
        observed.set(None);
        profile::begin();
        h.update(cx, |button, w, cx| {
            button.ink = ink;
            w.refresh();
            cx.notify();
        }).unwrap();
        cx.update_window(h.into(), |_, w, cx| w.draw(cx).clear(cx)).unwrap();
        let counters = profile::finish().unwrap();
        assert_eq!(observed.get(), Some(ink));
        if ink == Hsla::from(rgb(0x654321)) {
            assert!(counters.computations > 0);
            assert_eq!(counters.cache_hits, counters.computations);
        }
    }
}

#[gpui::test]
fn caption_tools_survive_back_button_changes(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(ActiveThemeState::default());
        cx.set_global(NativeStyleAudit::default());
    });
    let h = cx.add_window(|_, _| {
        let mut shell = AppShellView::new(&twilight_core::CoreRuntimeInfo::default());
        shell.model.window.has_player_bar = false;
        shell.model.bar_motion_ms = 0;
        shell
    });
    let mut tools = None;
    for back in [false, true, false] {
        h.update(cx, |shell, _, cx| {
            shell.model.can_go_back = back;
            cx.notify();
        }).unwrap();
        cx.update_window(h.into(), |_, w, cx| {
            cx.global::<NativeStyleAudit>().0.lock().clear();
            w.refresh();
            w.draw(cx).clear(cx);
            let styles = cx.global::<NativeStyleAudit>().0.lock();
            assert_eq!(styles.contains_key("title-bar-back.no-drag"), back);
            let current = &styles["title-bar-tools"];
            let first = tools.get_or_insert_with(|| current.clone());
            assert!(std::sync::Arc::ptr_eq(first, current), "tools rebuilt with back={back}");
        }).unwrap();
    }
}

#[gpui::test]
fn caption_reuses_each_mode_across_resizes(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(ActiveThemeState::default());
        cx.set_global(NativeStyleAudit::default());
    });
    let h = cx.add_window(|_, _| {
        let mut shell = AppShellView::new(&twilight_core::CoreRuntimeInfo::default());
        shell.model.window.has_player_bar = false;
        shell.model.bar_motion_ms = 0;
        shell
    });
    let mut roots = [None, None];
    for (width, immersive) in [
        (1280., false),
        (1250., true),
        (1040., true),
        (1180., false),
        (1280., true),
    ] {
        cx.simulate_window_resize(h.into(), size(px(width), px(820.)));
        h.update(cx, |shell, _, cx| {
            shell.model.window.width = width;
            shell.model.window.immersive = immersive;
            cx.notify();
        })
        .unwrap();
        cx.update_window(h.into(), |_, w, cx| {
            cx.global::<NativeStyleAudit>().0.lock().clear();
            // Exercise style replay even if GPUI could reuse the whole view.
            w.refresh();
            w.draw(cx).clear(cx);
            assert_eq!(w.viewport_size().width, px(width));
            let styles = cx.global::<NativeStyleAudit>().0.lock();
            let (classes, root) = styles
                .iter()
                .find(|(key, _)| key.starts_with("title-bar."))
                .unwrap();
            assert_eq!(classes.contains("title-bar-immersive"), immersive);
            let previous = roots[usize::from(immersive)].get_or_insert_with(|| root.clone());
            assert!(std::sync::Arc::ptr_eq(previous, root), "cache miss at {width}");
        })
        .unwrap();
    }
}
