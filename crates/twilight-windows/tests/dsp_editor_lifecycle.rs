use gpui::{WindowBackgroundAppearance, WindowBounds, WindowKind, px, size};
use twilight_windows::LogicalRect;
use twilight_windows::auxiliary::dsp_editor::{
    DETACHED_HEADER_DOCK_LABEL, DETACHED_HEADER_POPOUT_LABEL, DETACHED_PLACEHOLDER_BODY,
    DETACHED_PLACEHOLDER_DOCK_LABEL, DETACHED_PLACEHOLDER_FOCUS_LABEL, DETACHED_PLACEHOLDER_TITLE,
    detached_dsp_fallback_bg, detached_dsp_window_options,
    detached_dsp_window_options_with_display, is_hwnd_iconic_raw, post_close_hwnd_raw,
};
use twilight_windows::auxiliary::{
    AttachedDspPluginInfo, DSP_EDITOR_BACKGROUND_HEX, DSP_EDITOR_TITLE, DSP_EDITOR_WINDOW_NAME,
    DspEditorWindow, dsp_editor_interaction_window, dsp_editor_window_bounds,
    dsp_editor_window_options_for_plugin, is_dsp_editor_window_request,
};

#[test]
fn detached_dsp_window_options_match_electron_bounds_and_clamping() {
    let work_area = LogicalRect::new(100, 40, 1920, 1040);
    let opts = detached_dsp_window_options(work_area);
    let Some(WindowBounds::Windowed(bounds)) = opts.window_bounds else {
        panic!("expected Windowed bounds");
    };
    assert_eq!(f32::from(bounds.size.width), 1120.0);
    assert_eq!(f32::from(bounds.size.height), 800.0);
    assert_eq!(f32::from(bounds.origin.x), 500.0);
    assert_eq!(f32::from(bounds.origin.y), 160.0);
    assert_eq!(opts.window_min_size, Some(size(px(600.0), px(480.0))));
    assert_eq!(opts.kind, WindowKind::Normal);
    assert_eq!(opts.app_id.as_deref(), Some(DSP_EDITOR_WINDOW_NAME));
    assert_eq!(
        opts.window_background,
        WindowBackgroundAppearance::Opaque
    );
    assert!(opts.focus);
    assert!(opts.show);
    assert!(opts.is_movable);
    assert!(opts.is_resizable);
    assert!(opts.is_minimizable);
    let tb = opts.titlebar.expect("titlebar options");
    assert_eq!(tb.title.as_deref(), Some(DSP_EDITOR_TITLE));
    assert!(!tb.appears_transparent);

    // Small display clamps both window size and minimum size cleanly.
    let small_area = LogicalRect::new(0, 0, 500, 400);
    let small_opts = detached_dsp_window_options_with_display(small_area, None);
    let Some(WindowBounds::Windowed(small_bounds)) = small_opts.window_bounds else {
        panic!("expected Windowed bounds for small display");
    };
    assert_eq!(f32::from(small_bounds.size.width), 500.0);
    assert_eq!(f32::from(small_bounds.size.height), 400.0);
    assert_eq!(
        small_opts.window_min_size,
        Some(size(px(500.0), px(400.0)))
    );

    let (helper_bounds, (min_w, min_h)) = dsp_editor_window_bounds(small_area);
    assert_eq!((helper_bounds.width, helper_bounds.height), (500, 400));
    assert_eq!((min_w, min_h), (500, 400));
}

#[test]
fn detached_placeholder_constants_and_fallback_bg_match_electron() {
    assert_eq!(
        DETACHED_PLACEHOLDER_TITLE,
        "DSP 工作台已在独立窗口中打开"
    );
    assert_eq!(
        DETACHED_PLACEHOLDER_BODY,
        "草稿、试听与监测都在独立窗口中继续运行；收回后保持不变。"
    );
    assert_eq!(DETACHED_PLACEHOLDER_FOCUS_LABEL, "显示窗口");
    assert_eq!(DETACHED_PLACEHOLDER_DOCK_LABEL, "收回主窗口");
    assert_eq!(DETACHED_HEADER_DOCK_LABEL, "❐  收回");
    assert_eq!(DETACHED_HEADER_POPOUT_LABEL, "❐  弹出窗口");

    assert_eq!(DSP_EDITOR_BACKGROUND_HEX, "#202024");
    let bg = detached_dsp_fallback_bg();
    assert!((bg.a - 1.0).abs() < 1e-6);
    assert!(bg.l < 0.2);
}

#[test]
fn auxiliary_vst3_host_contract_and_hwnd_guards_remain_intact() {
    assert!(is_dsp_editor_window_request(
        "about:blank",
        DSP_EDITOR_WINDOW_NAME
    ));
    assert!(!is_dsp_editor_window_request(
        "https://example.com",
        DSP_EDITOR_WINDOW_NAME
    ));
    assert_eq!(
        dsp_editor_interaction_window(1, Some((2, true)), Some(2)),
        2
    );
    assert_eq!(
        dsp_editor_interaction_window(1, Some((2, true)), Some(1)),
        1
    );

    let mut host = DspEditorWindow::new(
        LogicalRect::new(0, 0, 1280, 720),
        Some(AttachedDspPluginInfo {
            plugin_id: "vst3.eq".into(),
            plugin_name: "Pro-Q".into(),
            node_id: "node-vst3-1".into(),
            child_hwnd_raw: 0,
            ..Default::default()
        }),
    );
    host.attach_native_child(AttachedDspPluginInfo {
        plugin_id: "vst3.comp".into(),
        plugin_name: "Pro-C".into(),
        node_id: "node-vst3-2".into(),
        child_hwnd_raw: 0,
        ..Default::default()
    });
    assert_eq!(
        host.attached_plugin.as_ref().map(|p| p.node_id.as_str()),
        Some("node-vst3-2")
    );

    // Invalid/zero raw HWNDs must safely return false without panicking.
    assert!(!is_hwnd_iconic_raw(0));
    assert!(!post_close_hwnd_raw(0));
}

#[test]
fn attached_dsp_plugin_info_serde_defaults_and_plugin_window_options_dpi_scaling() {
    let legacy_json = r#"{
        "pluginId": "CID-1",
        "pluginName": "LegacyPlugin",
        "nodeId": "vst-1"
    }"#;
    let parsed: AttachedDspPluginInfo = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(parsed.child_hwnd_raw, 0);
    assert_eq!(parsed.preferred_width, None);
    assert_eq!(parsed.preferred_height, None);
    assert!(!parsed.can_resize);
    assert_eq!(parsed.error_message, None);

    // 200% DPI: physical 1000x600 -> logical 500x300, centered in 1280x800 work area.
    let work_area = LogicalRect::new(100, 50, 1280, 800);
    let opts = dsp_editor_window_options_for_plugin(
        work_area,
        None,
        2.0,
        Some((1000, 600)),
        true,
        Some("Pro-Q 3 · VST3"),
    );
    let Some(WindowBounds::Windowed(bounds)) = opts.window_bounds else {
        panic!("expected Windowed bounds");
    };
    assert_eq!(f32::from(bounds.size.width), 500.0);
    assert_eq!(f32::from(bounds.size.height), 300.0);
    assert_eq!(f32::from(bounds.origin.x), 490.0);
    assert_eq!(f32::from(bounds.origin.y), 300.0);
    assert!(opts.is_resizable);
    assert_eq!(opts.window_min_size, Some(size(px(320.0), px(240.0))));
    assert_eq!(
        opts.titlebar.as_ref().and_then(|t| t.title.as_deref()),
        Some("Pro-Q 3 · VST3")
    );

    // Non-resizable plugin pins min_size to clamped logical size and disables resize.
    let small_work_area = LogicalRect::new(0, 0, 400, 300);
    let fixed_opts = dsp_editor_window_options_for_plugin(
        small_work_area,
        None,
        1.0,
        Some((800, 600)),
        false,
        None,
    );
    let Some(WindowBounds::Windowed(fixed_bounds)) = fixed_opts.window_bounds else {
        panic!("expected Windowed bounds");
    };
    assert_eq!(f32::from(fixed_bounds.size.width), 400.0);
    assert_eq!(f32::from(fixed_bounds.size.height), 300.0);
    assert!(!fixed_opts.is_resizable);
    assert_eq!(fixed_opts.window_min_size, Some(size(px(400.0), px(300.0))));
}

#[cfg(target_os = "windows")]
#[test]
fn dsp_editor_window_reparents_hidden_win32_child_uses_client_rect_and_fires_on_close_once() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GWL_STYLE, GetClientRect, GetParent, GetWindowLongPtrW,
        GetWindowRect, IsWindow, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, WS_CAPTION,
        WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_POPUP, WS_THICKFRAME,
    };
    use windows::core::w;

    unsafe {
        let host_hwnd = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("TestDspHost"),
            WS_POPUP,
            0,
            0,
            640,
            400,
            None,
            None,
            None,
            None,
        )
        .expect("create hidden host HWND");
        let child_hwnd = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("TestVst3Child"),
            WS_POPUP | WS_CAPTION | WS_THICKFRAME,
            0,
            0,
            300,
            200,
            None,
            None,
            None,
            None,
        )
        .expect("create hidden child HWND");

        let close_count = Arc::new(AtomicUsize::new(0));
        let resize_events = Arc::new(parking_lot::Mutex::new(Vec::<(i32, i32)>::new()));

        {
            let mut editor = DspEditorWindow::new(
                LogicalRect::new(0, 0, 1280, 800),
                Some(AttachedDspPluginInfo {
                    plugin_id: "cid-test".into(),
                    plugin_name: "TestPlugin".into(),
                    node_id: "vst-1".into(),
                    child_hwnd_raw: child_hwnd.0 as isize,
                    preferred_width: Some(640),
                    preferred_height: Some(400),
                    can_resize: true,
                    error_message: None,
                }),
            );
            let c_close = close_count.clone();
            editor.on_close = Some(Arc::new(move || {
                c_close.fetch_add(1, Ordering::AcqRel);
            }));
            let c_resize = resize_events.clone();
            editor.on_resize = Some(Arc::new(move |w, h| {
                c_resize.lock().push((w, h));
            }));

            // First sync reparents child into host and sizes to host's physical GetClientRect.
            editor.sync_native_child_to_host_hwnd(host_hwnd.0 as isize, (100.0, 100.0), 1.5);
            // Second sync with unchanged host size must NOT trigger redundant on_resize.
            editor.sync_native_child_to_host_hwnd(host_hwnd.0 as isize, (100.0, 100.0), 1.5);

            assert_eq!(GetParent(child_hwnd).ok(), Some(host_hwnd));
            let host_style = GetWindowLongPtrW(host_hwnd, GWL_STYLE) as u32;
            assert_ne!(host_style & WS_CLIPCHILDREN.0, 0);
            let child_style = GetWindowLongPtrW(child_hwnd, GWL_STYLE) as u32;
            assert_ne!(child_style & WS_CHILD.0, 0);
            assert_ne!(child_style & WS_CLIPSIBLINGS.0, 0);
            assert_eq!(child_style & (WS_POPUP.0 | WS_CAPTION.0 | WS_THICKFRAME.0), 0);

            let mut host_client = RECT::default();
            GetClientRect(host_hwnd, &mut host_client).unwrap();
            let mut child_rect = RECT::default();
            GetWindowRect(child_hwnd, &mut child_rect).unwrap();
            assert_eq!(
                child_rect.right - child_rect.left,
                host_client.right - host_client.left
            );
            assert_eq!(
                child_rect.bottom - child_rect.top,
                host_client.bottom - host_client.top
            );
            assert_eq!(
                *resize_events.lock(),
                vec![(
                    host_client.right - host_client.left,
                    host_client.bottom - host_client.top
                )]
            );

            // Resize host HWND -> sync updates child to new physical client rect.
            SetWindowPos(host_hwnd, None, 0, 0, 720, 480, SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
            editor.sync_native_child_to_host_hwnd(host_hwnd.0 as isize, (100.0, 100.0), 1.5);
            GetClientRect(host_hwnd, &mut host_client).unwrap();
            GetWindowRect(child_hwnd, &mut child_rect).unwrap();
            assert_eq!(
                child_rect.right - child_rect.left,
                host_client.right - host_client.left
            );
            assert_eq!(
                child_rect.bottom - child_rect.top,
                host_client.bottom - host_client.top
            );
            assert_eq!(resize_events.lock().len(), 2);
        }

        // Drop must unparent child HWND and fire on_close exactly once.
        assert_eq!(close_count.load(Ordering::Acquire), 1);
        assert!(IsWindow(Some(child_hwnd)).as_bool());
        assert_ne!(GetParent(child_hwnd).ok(), Some(host_hwnd));

        let _ = DestroyWindow(child_hwnd);
        let _ = DestroyWindow(host_hwnd);
    }
}

#[cfg(target_os = "windows")]
#[test]
fn dsp_editor_window_attach_native_child_swaps_and_unparents_previous_child() {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetParent, IsWindow, WS_CAPTION, WS_POPUP, WS_THICKFRAME,
    };
    use windows::core::w;

    unsafe {
        let host_hwnd = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("TestDspHostSwap"),
            WS_POPUP,
            0,
            0,
            640,
            400,
            None,
            None,
            None,
            None,
        )
        .expect("create host HWND");
        let child_1 = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("TestVst3Child1"),
            WS_POPUP | WS_CAPTION | WS_THICKFRAME,
            0,
            0,
            300,
            200,
            None,
            None,
            None,
            None,
        )
        .expect("create child_1 HWND");
        let child_2 = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("TestVst3Child2"),
            WS_POPUP | WS_CAPTION | WS_THICKFRAME,
            0,
            0,
            320,
            240,
            None,
            None,
            None,
            None,
        )
        .expect("create child_2 HWND");

        {
            let mut editor = DspEditorWindow::new(
                LogicalRect::new(0, 0, 1280, 800),
                Some(AttachedDspPluginInfo {
                    plugin_id: "cid-1".into(),
                    plugin_name: "Plugin1".into(),
                    node_id: "vst-1".into(),
                    child_hwnd_raw: child_1.0 as isize,
                    ..Default::default()
                }),
            );
            editor.sync_native_child_to_host_hwnd(host_hwnd.0 as isize, (100.0, 100.0), 1.0);
            assert_eq!(GetParent(child_1).ok(), Some(host_hwnd));

            // Swapping to child_2 must unparent child_1 immediately.
            editor.attach_native_child(AttachedDspPluginInfo {
                plugin_id: "cid-2".into(),
                plugin_name: "Plugin2".into(),
                node_id: "vst-2".into(),
                child_hwnd_raw: child_2.0 as isize,
                ..Default::default()
            });
            assert!(IsWindow(Some(child_1)).as_bool());
            assert_ne!(GetParent(child_1).ok(), Some(host_hwnd));

            editor.sync_native_child_to_host_hwnd(host_hwnd.0 as isize, (100.0, 100.0), 1.0);
            assert_eq!(GetParent(child_2).ok(), Some(host_hwnd));
        }

        assert_ne!(GetParent(child_2).ok(), Some(host_hwnd));
        let _ = DestroyWindow(child_2);
        let _ = DestroyWindow(child_1);
        let _ = DestroyWindow(host_hwnd);
    }
}
