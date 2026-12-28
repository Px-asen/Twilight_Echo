use std::sync::{Arc, Mutex};
use twilight_core::CoreRuntimeInfo;
use twilight_shell::AppShellView;
use twilight_shell::drawers::{
    HIFI_DEFAULT_WIDTH_PX, HIFI_MAX_WIDTH_PX, HIFI_MIN_WIDTH_PX, HIFI_TOP_LEFT_RADIUS_PX,
    LIBRARY_QUEUE_MAX_SCROLL_HEIGHT_PX, PLAYBACK_QUEUE_OVERSCAN, PLAYBACK_QUEUE_ROW_HEIGHT_PX,
    VOLUME_SLIDER_TRACK_HEIGHT_PX, VOLUME_SLIDER_TRACK_WIDTH_PX, clamp_hifi_panel_width,
    get_playback_queue_window, is_volume_unity, library_queue_scroll_geometry,
    playback_queue_scroll_top_for_index, resolve_hifi_panel_rect, resolve_queue_drawer_rect,
    volume_from_vertical_pointer,
};
use twilight_shell::metrics::{
    BREAKPOINT_MICRO_LAYOUT_PX, BREAKPOINT_NARROW_PLAYER_PX, BREAKPOINT_NAVIGATION_DRAWER_PX,
    BREAKPOINT_SHELL_COMPACT_PX, DEFAULT_WINDOW_HEIGHT_PX, DEFAULT_WINDOW_WIDTH_PX,
    MIN_WINDOW_HEIGHT_PX, MIN_WINDOW_WIDTH_PX, SCROLL_BEHIND_CAPTION_TOP_PADDING_PX,
    ShellBreakpoints, ShellRect, ShellSize, TITLEBAR_HEIGHT_PX, WINDOW_CONTENT_TOP_PX,
    WINDOW_SURFACE_INSET_PX, WINDOW_SURFACE_RADIUS_PX, clamp_window_size,
    resolve_shell_frame_metrics,
};
use twilight_shell::player_bar::{
    ALL_PLAYER_BAR_CONTROLS, AUTO_HIDE_DELAY_DEFAULT_MS, AUTO_HIDE_REVEAL_THRESHOLD_DEFAULT_PX,
    AutoHideController, COMPACT_PLAYER_HEIGHT_PX, COMPACT_PLAYER_VISUALIZER_HEIGHT_PX,
    COMPACT_VISUALIZER_BAND_COUNT,
    MINI_PLAYER_HEIGHT_PX, MINI_PLAYER_MAX_WIDTH_PX, MINI_PLAYER_RADIUS_PX, PlayerBarControlId,
    PlayerBarMode, PlayerBarVisibility, STANDARD_PLAYER_BOTTOM_PX,
    STANDARD_PLAYER_HEIGHT_ATTACHED_LYRIC_PX, STANDARD_PLAYER_HEIGHT_DEFAULT_PX,
    STANDARD_PLAYER_MAX_WIDTH_PX, STANDARD_PLAYER_RADIUS_PX, STANDARD_PLAYER_SIDE_MARGIN_PX,
    compact_skyline_bands, compute_standard_bar_height_px, normalize_player_bar_regions,
    resolve_player_bar_geometry, resolve_player_bar_presentation, should_reveal_for_pointer,
    unplaced_player_bar_controls,
};
use twilight_shell::shell_grid::{
    ShellGridSlotSizes, resolve_preset_shell_profile, solve_axis_tracks, solve_shell_layout_grid,
};
use twilight_shell::side_menu::{
    SIDE_MENU_CHILD_ROW_HEIGHT_PX, SIDE_MENU_OVERLAP_GAP_PX, SIDE_MENU_ROW_HEIGHT_PX,
    SIDE_MENU_SLIDE_DURATION_MS, SIDE_MENU_TREE_STEM_LEFT_COMPACT_PX,
    SIDE_MENU_TREE_STEM_LEFT_EXPANDED_PX, SIDE_MENU_TREE_STEM_LEFT_RAIL_PX, SideMenuStyle,
    compute_side_menu_clearance, evaluate_cubic_bezier, interpolate_side_menu_translate_x,
    resolve_side_menu_geometry,
};
use twilight_shell::title_bar::{
    TITLEBAR_CLOSE_HOVER_RGB, TITLEBAR_CONTROL_HEIGHT_PX, TITLEBAR_CONTROL_WIDTH_PX,
    TITLEBAR_LEADING_INSET_PX, TITLEBAR_NOTIFICATION_DOT_SIZE_PX, TITLEBAR_PILL_HEIGHT_PX,
    TITLEBAR_PILL_INSET_X_PX, TITLEBAR_PILL_INSET_Y_PX, TITLEBAR_PILL_RADIUS_PX,
    TITLEBAR_PILL_WIDTH_PX, TITLEBAR_TOOLS_RULE_HEIGHT_PX, TITLEBAR_TOOLS_RULE_WIDTH_PX,
    TITLEBAR_USES_NATIVE_WINDOW_CONTROLS, TitleBarItemKind, TitleBarTool,
    compute_title_bar_layout,
};
use twilight_shell::view_model::{PluginTitleButton, ShellAction, ShellActions, ShellViewModel};
use twilight_theme::layout::{
    ThemeShellGrid, ThemeShellGridArea, ThemeShellLayout, ThemeShellNavigationMode,
    ThemeShellSlotId, ThemeShellTrackId,
};
use twilight_theme::presets::{BUILT_IN_THEME_PRESET_IDS, BuiltInThemePresetId};
use twilight_ui::ShellMetrics;

#[test]
fn window_size_defaults_minimums_and_clamping() {
    assert_eq!(DEFAULT_WINDOW_WIDTH_PX, 1495.0);
    assert_eq!(DEFAULT_WINDOW_HEIGHT_PX, 883.0);
    assert_eq!(MIN_WINDOW_WIDTH_PX, 760.0);
    assert_eq!(MIN_WINDOW_HEIGHT_PX, 692.0);

    let default_clamped = clamp_window_size(None, None, 1920.0, 1080.0);
    assert_eq!(default_clamped.width, 1495.0);
    assert_eq!(default_clamped.height, 883.0);

    let min_clamped = clamp_window_size(Some(300.0), Some(400.0), 1920.0, 1080.0);
    assert_eq!(min_clamped.width, 760.0);
    assert_eq!(min_clamped.height, 692.0);

    let work_area_clamped = clamp_window_size(Some(1495.0), Some(883.0), 1024.0, 720.0);
    assert_eq!(work_area_clamped.width, 1024.0);
    assert_eq!(work_area_clamped.height, 720.0);
}

#[test]
fn breakpoints_and_shell_frame_insets_match_live_css() {
    assert_eq!(TITLEBAR_HEIGHT_PX, 40.0);
    assert_eq!(WINDOW_SURFACE_INSET_PX, 4.0);
    assert_eq!(WINDOW_CONTENT_TOP_PX, 44.0);
    assert_eq!(SCROLL_BEHIND_CAPTION_TOP_PADDING_PX, 68.0);
    assert_eq!(WINDOW_SURFACE_RADIUS_PX, 8.0);

    let bp_wide = ShellBreakpoints::from_width(1495.0);
    assert!(!bp_wide.below_1120_stage_compact);
    assert!(!bp_wide.below_900_navigation_drawer);

    let bp_900 = ShellBreakpoints::from_width(BREAKPOINT_NAVIGATION_DRAWER_PX);
    assert!(bp_900.below_1120_stage_compact);
    assert!(bp_900.below_1024_desktop_compact);
    assert!(bp_900.below_900_navigation_drawer);
    assert!(!bp_900.below_760_shell_compact);

    let bp_620 = ShellBreakpoints::from_width(BREAKPOINT_MICRO_LAYOUT_PX);
    assert!(bp_620.below_760_shell_compact);
    assert!(bp_620.below_680_narrow_player);
    assert!(bp_620.below_620_micro_layout);

    // Default inset mode (`4px` inset, `44px` content top).
    let inset_frame =
        resolve_shell_frame_metrics(1495.0, 883.0, true, 236.0, 72.15, 14.0, false, false);
    assert_eq!(inset_frame.content_rect.x, 4.0);
    assert_eq!(inset_frame.content_rect.y, 44.0);
    assert_eq!(inset_frame.content_rect.width, 1487.0);
    assert_eq!(inset_frame.content_rect.height, 835.0);
    assert_eq!(inset_frame.content_radii.top_left, 8.0);
    assert!(inset_frame.sidebar_pushes_content);
    assert_eq!(inset_frame.content_left_padding, 236.0);

    // Scroll-behind-caption mode: top resets to 0 with flat top corners + 68px inner clearance.
    let scroll_frame =
        resolve_shell_frame_metrics(1495.0, 883.0, true, 236.0, 72.15, 14.0, false, true);
    assert_eq!(scroll_frame.content_rect.y, 0.0);
    assert_eq!(scroll_frame.content_radii.top_left, 0.0);
    assert_eq!(scroll_frame.content_radii.top_right, 0.0);
    assert_eq!(scroll_frame.content_radii.bottom_right, 8.0);
    assert_eq!(scroll_frame.scroll_caption_top_padding, 68.0);

    // Immersive full-bleed mode: zero insets, zero corners.
    let imm_frame =
        resolve_shell_frame_metrics(1495.0, 883.0, true, 236.0, 72.15, 14.0, true, true);
    assert_eq!(
        imm_frame.content_rect,
        ShellRect::new(0.0, 0.0, 1495.0, 883.0)
    );
    assert_eq!(imm_frame.content_radii.bottom_right, 0.0);
    assert!(!imm_frame.sidebar_pushes_content);
    assert_eq!(imm_frame.content_left_padding, 0.0);
}

#[test]
fn shell_grid_4x4_solver_and_all_7_preset_layouts() {
    // Track solver honors min-width + fr ratios cleanly.
    let cols = solve_axis_tracks(
        &[
            ThemeShellTrackId::Narrow,
            ThemeShellTrackId::Standard,
            ThemeShellTrackId::Fill,
            ThemeShellTrackId::Double,
        ],
        1000.0,
        &[0.0; 4],
    );
    assert_eq!(cols.len(), 4);
    let total_w: f32 = cols.iter().map(|s| s.size).sum();
    assert!((total_w - 1000.0).abs() < 0.01);
    assert!(cols[0].size >= 56.0);
    assert!(cols[1].size >= 164.0);
    assert!(cols[3].size > cols[2].size);

    let layout = ThemeShellLayout {
        desktop: ThemeShellGrid {
            columns: vec![ThemeShellTrackId::Auto, ThemeShellTrackId::Fill],
            rows: vec![
                ThemeShellTrackId::Auto,
                ThemeShellTrackId::Fill,
                ThemeShellTrackId::Auto,
            ],
            areas: vec![
                vec![
                    ThemeShellGridArea::Slot(ThemeShellSlotId::TitleBar),
                    ThemeShellGridArea::Slot(ThemeShellSlotId::TitleBar),
                ],
                vec![
                    ThemeShellGridArea::Slot(ThemeShellSlotId::Navigation),
                    ThemeShellGridArea::Slot(ThemeShellSlotId::Content),
                ],
                vec![
                    ThemeShellGridArea::Slot(ThemeShellSlotId::PlayerBar),
                    ThemeShellGridArea::Slot(ThemeShellSlotId::PlayerBar),
                ],
            ],
        },
        compact: Some(ThemeShellGrid {
            columns: vec![ThemeShellTrackId::Fill],
            rows: vec![
                ThemeShellTrackId::Auto,
                ThemeShellTrackId::Fill,
                ThemeShellTrackId::Auto,
            ],
            areas: vec![
                vec![ThemeShellGridArea::Slot(ThemeShellSlotId::TitleBar)],
                vec![ThemeShellGridArea::Slot(ThemeShellSlotId::Content)],
                vec![ThemeShellGridArea::Slot(ThemeShellSlotId::PlayerBar)],
            ],
        }),
        navigation: Some(ThemeShellNavigationMode::Persistent),
    };

    let desktop = solve_shell_layout_grid(
        &layout,
        ShellSize {
            width: 1280.0,
            height: 800.0,
        },
        ShellGridSlotSizes::default(),
    )
    .expect("valid desktop custom layout");
    assert_eq!(desktop.title_bar, ShellRect::new(0.0, 0.0, 1280.0, 40.0));
    assert!(desktop.navigation.is_some());
    assert!(!desktop.navigation_is_temporary_overlay);
    let pb = desktop.player_bar.expect("desktop player_bar rect");
    assert_eq!(pb.x, 0.0);
    assert!((pb.y - (800.0 - 72.15)).abs() < 0.01);
    assert_eq!(pb.width, 1280.0);
    assert!((pb.height - 72.15).abs() < 0.01);

    // Compact threshold switches to compact grid & temporary overlay when navigation is open.
    let compact = solve_shell_layout_grid(
        &layout,
        ShellSize {
            width: BREAKPOINT_SHELL_COMPACT_PX,
            height: 700.0,
        },
        ShellGridSlotSizes::default(),
    )
    .expect("valid compact custom layout");
    assert!(compact.navigation_is_temporary_overlay);
    assert_eq!(compact.navigation.map(|n| n.x), Some(4.0));

    // Verify all 7 preset structural definitions match reference stylesheets.
    assert_eq!(BUILT_IN_THEME_PRESET_IDS.len(), 7);
    let obsidian = resolve_preset_shell_profile(BuiltInThemePresetId::ObsidianGlass);
    assert_eq!(obsidian.navigation.outer_radii.top_right, 0.0);
    assert_eq!(obsidian.navigation.outer_radii.bottom_right, 0.0);
    assert_eq!(obsidian.navigation.top_inset_px, Some(44.0));
    assert_eq!(obsidian.navigation.bottom_inset_px, Some(4.0));
    assert_eq!(obsidian.navigation.item_height_px, 45.0);
    assert_eq!(obsidian.default_player_bar_mode, PlayerBarMode::Compact);

    let paper = resolve_preset_shell_profile(BuiltInThemePresetId::PaperLight);
    assert_eq!(paper.navigation.outer_radii.bottom_right, 0.0);

    let neon = resolve_preset_shell_profile(BuiltInThemePresetId::NeonGradient);
    let chamfer = neon.chamfer.expect("neon chamfer spec");
    assert_eq!(chamfer.card_cut_px, 22.0);
    assert_eq!(chamfer.tile_cut_px, 12.0);
    assert!(neon.navigation.vertical_tile_items);

    let studio = resolve_preset_shell_profile(BuiltInThemePresetId::StudioSplit);
    assert!(studio.navigation.studio_rack_headers);
    assert_eq!(studio.navigation.item_height_px, 34.0);

    let zen = resolve_preset_shell_profile(BuiltInThemePresetId::ZenMinimal);
    assert_eq!(zen.content_max_width_px, Some(900.0));
    assert!(zen.default_rail_navigation);
    assert_eq!(zen.navigation.active_dot_size_px, Some(3.0));
}

#[test]
fn title_bar_hitboxes_pills_rule_dot_and_win32_close() {
    assert_eq!(TITLEBAR_CONTROL_WIDTH_PX, 46.0);
    assert_eq!(TITLEBAR_CONTROL_HEIGHT_PX, 40.0);
    assert_eq!(TITLEBAR_PILL_INSET_Y_PX, 5.0);
    assert_eq!(TITLEBAR_PILL_INSET_X_PX, 7.0);
    assert_eq!(TITLEBAR_PILL_WIDTH_PX, 32.0);
    assert_eq!(TITLEBAR_PILL_HEIGHT_PX, 30.0);
    assert_eq!(TITLEBAR_PILL_RADIUS_PX, 9.0);
    assert_eq!(TITLEBAR_CLOSE_HOVER_RGB, 0xe81123);

    let mut model = ShellViewModel::default();
    model.can_go_back = true;
    model.can_go_forward = true;
    model.unread_notices = 2;
    model.active_tool = Some(TitleBarTool::Settings);
    model.plugin_title_buttons.push(PluginTitleButton {
        plugin_id: "lyrics".into(),
        button_id: "sync".into(),
        title: "Sync".into(),
        active: false,
    });

    let layout = compute_title_bar_layout(1495.0, &model);
    assert_eq!(layout.bounds, ShellRect::new(0.0, 0.0, 1495.0, 40.0));

    assert!(layout.find(&TitleBarItemKind::Forward).is_none(), "the mouse forward stack is not a second caption button");
    let back = layout.find(&TitleBarItemKind::Back).unwrap();
    assert_eq!(
        back.hitbox,
        ShellRect::new(TITLEBAR_LEADING_INSET_PX, 0.0, 46.0, 40.0)
    );
    assert_eq!(
        back.visual_pill,
        Some(ShellRect::new(
            7.0 + TITLEBAR_LEADING_INSET_PX,
            5.0,
            32.0,
            30.0
        ))
    );

    let settings = layout
        .find(&TitleBarItemKind::Tool(TitleBarTool::Settings))
        .unwrap();
    assert!(settings.pressed);

    if TITLEBAR_USES_NATIVE_WINDOW_CONTROLS {
        assert!(layout.find(&TitleBarItemKind::Close).is_none());
        assert!(layout.find(&TitleBarItemKind::Minimize).is_none());
        assert!(layout.find(&TitleBarItemKind::MaximizeOrRestore).is_none());
        assert!(layout.divider_rule.is_none());
    } else {
        let close = layout.find(&TitleBarItemKind::Close).unwrap();
        assert_eq!(close.hitbox, ShellRect::new(1495.0 - 46.0, 0.0, 46.0, 40.0));
        assert!(close.visual_pill.is_none());

        let rule = layout.divider_rule.expect("1x16 divider rule");
        assert_eq!(rule.width, TITLEBAR_TOOLS_RULE_WIDTH_PX);
        assert_eq!(rule.height, TITLEBAR_TOOLS_RULE_HEIGHT_PX);
        assert_eq!(rule.y, 12.0);
    }

    let dot = layout
        .notification_dot
        .expect("5x5 unread notification dot");
    assert_eq!(dot.width, TITLEBAR_NOTIFICATION_DOT_SIZE_PX);
    assert_eq!(dot.height, TITLEBAR_NOTIFICATION_DOT_SIZE_PX);
    assert_eq!(dot.y, 11.0);

    assert!(layout.drag_region.width > 500.0);

    // Close-only mode omits all navigation/tools and leaves only the Win32 close button.
    // macOS has no custom caption controls at all, so nothing is left there.
    model.window.close_only = true;
    let close_only_layout = compute_title_bar_layout(1495.0, &model);
    if TITLEBAR_USES_NATIVE_WINDOW_CONTROLS {
        assert!(close_only_layout.buttons.is_empty());
    } else {
        assert_eq!(close_only_layout.buttons.len(), 1);
        assert_eq!(close_only_layout.buttons[0].kind, TitleBarItemKind::Close);
    }
    assert!(close_only_layout.divider_rule.is_none());
}

#[test]
fn side_menu_widths_easing_tree_stems_and_playbar_clearance() {
    assert_eq!(SideMenuStyle::Expanded.width_px(1200.0, 14.0), 208.0);
    assert_eq!(SideMenuStyle::Expanded.width_px(1400.0, 14.0), 224.0);
    assert_eq!(SideMenuStyle::Expanded.width_px(1600.0, 14.0), 236.0);
    assert_eq!(SideMenuStyle::Compact.width_px(1495.0, 14.0), 192.0);
    assert_eq!(SideMenuStyle::Rail.width_px(1495.0, 14.0), 72.0);

    assert_eq!(SIDE_MENU_ROW_HEIGHT_PX, 40.0);
    assert_eq!(SIDE_MENU_CHILD_ROW_HEIGHT_PX, 36.0);
    assert_eq!(SIDE_MENU_TREE_STEM_LEFT_EXPANDED_PX, 23.0);
    assert_eq!(SIDE_MENU_TREE_STEM_LEFT_COMPACT_PX, 28.0);
    assert_eq!(SIDE_MENU_TREE_STEM_LEFT_RAIL_PX, 5.0);

    // Verify 280ms cubic-bezier(0.22, 1, 0.36, 1) monotonic fast-out-quint shape.
    assert_eq!(evaluate_cubic_bezier(0.0, 0.22, 1.0, 0.36, 1.0), 0.0);
    assert_eq!(evaluate_cubic_bezier(1.0, 0.22, 1.0, 0.36, 1.0), 1.0);
    let q = evaluate_cubic_bezier(0.25, 0.22, 1.0, 0.36, 1.0);
    assert!(q > 0.70, "expected out-quint fast start at t=0.25, got {q}");

    let tx_start = interpolate_side_menu_translate_x(0.0, true, 236.0, 4.0);
    let tx_end = interpolate_side_menu_translate_x(SIDE_MENU_SLIDE_DURATION_MS, true, 236.0, 4.0);
    assert_eq!(tx_start, -240.0);
    assert_eq!(tx_end, 0.0);

    // Overlap clearance test (`SIDE_MENU_OVERLAP_GAP = 10px`).
    let nav_rect = ShellRect::new(4.0, 44.0, 236.0, 835.0);
    let tool_rect = ShellRect::new(16.0, 800.0, 212.0, 40.0);
    let compact_bar = ShellRect::new(0.0, 883.0 - 72.0, 1495.0, 72.0);
    let overlap = compute_side_menu_clearance(
        883.0,
        true,
        true,
        false,
        false,
        nav_rect,
        Some(compact_bar),
        &[tool_rect],
    );
    assert_eq!(
        overlap.side_menu_tools_clearance,
        (nav_rect.bottom() - compact_bar.y + SIDE_MENU_OVERLAP_GAP_PX).round()
    );

    // Auto-hidden bar must drop clearance to 0.
    let hidden_bar = compute_side_menu_clearance(
        883.0,
        true,
        true,
        true,
        false,
        nav_rect,
        Some(compact_bar),
        &[tool_rect],
    );
    assert_eq!(hidden_bar.side_menu_tools_clearance, 0.0);

    // Drawer switch at <=900px.
    let mut model = ShellViewModel::default();
    model.window.width = 900.0;
    let geom_900 = resolve_side_menu_geometry(&model, None);
    assert!(geom_900.is_overlay_drawer);
}

#[test]
fn player_bar_modes_15_controls_autohide_and_160_band_skyline() {
    assert_eq!(ALL_PLAYER_BAR_CONTROLS.len(), 15);
    assert!(
        (compute_standard_bar_height_px(14.0, 44.0, 32.0) - STANDARD_PLAYER_HEIGHT_DEFAULT_PX)
            .abs()
            < 0.001
    );
    assert!(
        (compute_standard_bar_height_px(14.0, 44.0, 40.0)
            - STANDARD_PLAYER_HEIGHT_ATTACHED_LYRIC_PX)
            .abs()
            < 0.001
    );

    let mut model = ShellViewModel::default();
    let std_geom = resolve_player_bar_geometry(&model);
    assert_eq!(std_geom.corner_radii.top_left, STANDARD_PLAYER_RADIUS_PX);
    assert!((std_geom.bounds.height - 72.15).abs() < 0.01);
    assert!(std_geom.bounds.width <= STANDARD_PLAYER_MAX_WIDTH_PX);
    assert_eq!(
        std_geom.bounds.y,
        model.window.height - STANDARD_PLAYER_BOTTOM_PX - std_geom.bounds.height
    );
    assert!(std_geom.bounds.x >= STANDARD_PLAYER_SIDE_MARGIN_PX);

    // Attached lyric taller bar (80.15px).
    model.playback.attached_lyric_mode = true;
    let attached_geom = resolve_player_bar_geometry(&model);
    assert!((attached_geom.bounds.height - 80.15).abs() < 0.01);

    // Compact mode (72px normal, taller with the playing page's spectrum).
    model.player_bar_mode = PlayerBarMode::Compact;
    let compact_home = resolve_player_bar_geometry(&model);
    assert_eq!(compact_home.bounds.height, COMPACT_PLAYER_HEIGHT_PX);
    assert_eq!(compact_home.bounds.x, 0.0);

    model.window.immersive = true;
    model.compact_visualizer_enabled = true;
    let compact_vis_desktop = resolve_player_bar_geometry(&model);
    assert_eq!(
        compact_vis_desktop.bounds.height,
        COMPACT_PLAYER_VISUALIZER_HEIGHT_PX
    );

    model.window.width = BREAKPOINT_SHELL_COMPACT_PX;
    let compact_vis_narrow = resolve_player_bar_geometry(&model);
    assert_eq!(
        compact_vis_narrow.bounds.height,
        COMPACT_PLAYER_VISUALIZER_HEIGHT_PX
    );
    // The spectrum must not squeeze the controls, nor hide the end of the queue drawer.
    for (width, height) in [(1495.0, 883.0), (760.0, 560.0)] {
        let bar = ShellRect::new(0.0, height - COMPACT_PLAYER_VISUALIZER_HEIGHT_PX, width, COMPACT_PLAYER_VISUALIZER_HEIGHT_PX);
        let queue = resolve_queue_drawer_rect(width, height, bar);
        assert!(queue.bottom() < bar.y && queue.y >= 48.0, "{queue:?} over {bar:?}");
    }
    assert!(compact_vis_narrow.bounds.height - compact_vis_narrow.visualizer_stage_height_px >= COMPACT_PLAYER_HEIGHT_PX);

    // Narrow player bar column gap below 680px.
    model.window.width = BREAKPOINT_NARROW_PLAYER_PX;
    model.player_bar_mode = PlayerBarMode::Standard;
    model.window.immersive = false;
    assert_eq!(resolve_player_bar_geometry(&model).column_gap_px, 8.0);

    // Mini bar metrics.
    model.player_bar_mode = PlayerBarMode::Mini;
    model.window.width = 1495.0;
    let mini = resolve_player_bar_geometry(&model);
    assert_eq!(mini.bounds.height, MINI_PLAYER_HEIGHT_PX);
    assert_eq!(mini.corner_radii.top_left, MINI_PLAYER_RADIUS_PX);
    assert!(mini.bounds.width <= MINI_PLAYER_MAX_WIDTH_PX);

    // 15 control normalization & unplaced diffing.
    let norm = normalize_player_bar_regions(
        Some(&[PlayerBarControlId::Cover, PlayerBarControlId::Favorite]),
        Some(&[]),
        Some(&[PlayerBarControlId::Favorite, PlayerBarControlId::Queue]),
        PlayerBarMode::Standard,
    );
    assert_eq!(
        norm.left,
        vec![PlayerBarControlId::Cover, PlayerBarControlId::Favorite]
    );
    // Duplicate Favorite in right is dropped, and Transport is restored since no play button remained!
    assert_eq!(norm.center, vec![PlayerBarControlId::Transport]);
    assert_eq!(norm.right, vec![PlayerBarControlId::Queue]);
    let unplaced = unplaced_player_bar_controls(&norm);
    assert_eq!(unplaced.len(), 11);

    // AutoHide presentation narrowing & timer.
    let pres_std = resolve_player_bar_presentation(
        PlayerBarMode::Standard,
        None,
        PlayerBarVisibility::AutoHide,
        None,
        false,
    );
    assert!(!pres_std.auto_hide);

    let pres_mini = resolve_player_bar_presentation(
        PlayerBarMode::Mini,
        None,
        PlayerBarVisibility::AutoHide,
        None,
        false,
    );
    assert!(pres_mini.auto_hide);

    assert!(should_reveal_for_pointer(
        780.0,
        900.0,
        AUTO_HIDE_REVEAL_THRESHOLD_DEFAULT_PX
    ));
    assert!(!should_reveal_for_pointer(
        779.0,
        900.0,
        AUTO_HIDE_REVEAL_THRESHOLD_DEFAULT_PX
    ));
    assert!(!should_reveal_for_pointer(f32::NAN, 900.0, 120.0));

    let mut auto_hide = AutoHideController::new(true, 120.0, AUTO_HIDE_DELAY_DEFAULT_MS);
    assert!(auto_hide.revealed);
    auto_hide.advance_time_ms(899);
    assert!(auto_hide.revealed);
    auto_hide.advance_time_ms(1);
    assert!(!auto_hide.revealed);
    auto_hide.on_pointer_move(860.0, 883.0);
    assert!(auto_hide.revealed);

    // 160-band skyline visualizer.
    let silent = compact_skyline_bands(&[], &[], COMPACT_VISUALIZER_BAND_COUNT);
    assert_eq!(silent.len(), 160);
    assert!(silent.iter().all(|&b| b == 0.0));

    let spectrum = vec![0.8, 0.6, 0.5, 0.3, 0.2, 0.1, 0.05, 0.02];
    let waveform = vec![-0.4, 0.45, -0.2, 0.35, -0.1, 0.25];
    let skyline = compact_skyline_bands(&spectrum, &waveform, COMPACT_VISUALIZER_BAND_COUNT);
    assert_eq!(skyline.len(), 160);
    assert!(skyline.iter().all(|&b| (0.0..=1.0).contains(&b)));
    assert!(skyline[0] > skyline[150]);
}

#[test]
fn drawers_and_m0_compatibility_behave_accurately() {
    // Volume drawer (28x96 track + Unity 0dB).
    assert_eq!(VOLUME_SLIDER_TRACK_WIDTH_PX, 28.0);
    assert_eq!(VOLUME_SLIDER_TRACK_HEIGHT_PX, 96.0);
    assert_eq!(volume_from_vertical_pointer(0.0), 1.0);
    assert_eq!(volume_from_vertical_pointer(48.0), 0.5);
    assert_eq!(volume_from_vertical_pointer(96.0), 0.0);
    assert_eq!(volume_from_vertical_pointer(f32::NAN), 0.0);
    assert!(is_volume_unity(1.0));
    assert!(!is_volume_unity(0.8));

    // Queue drawer virtualization over 100k and 500k rows.
    assert_eq!(PLAYBACK_QUEUE_ROW_HEIGHT_PX, 54.0);
    assert_eq!(PLAYBACK_QUEUE_OVERSCAN, 6);
    let w_100k = get_playback_queue_window(100_000, 5400.0, 324.0, 54.0, 6);
    assert_eq!(w_100k.start, 94);
    assert_eq!(w_100k.end, 112);

    let g_500k = library_queue_scroll_geometry(500_000, 324.0, 8_000_000.0);
    assert_eq!(g_500k.physical_height, LIBRARY_QUEUE_MAX_SCROLL_HEIGHT_PX);
    assert!(g_500k.scale > 1.0);
    assert!(g_500k.window.end <= 500_000);

    let center_scroll = playback_queue_scroll_top_for_index(1000, 5000, 324.0);
    assert!((center_scroll - (1000.0 * 54.0 - 135.0)).abs() < 0.01);

    let q_rect = resolve_queue_drawer_rect(
        1495.0,
        883.0,
        ShellRect::new(157.5, 796.85, 1180.0, 72.15),
    );
    assert_eq!(q_rect.width, 480.0);
    assert!(q_rect.bottom() < 796.85);

    // HiFi sidebar drag clamp (440px default, 320..=800px).
    assert_eq!(HIFI_DEFAULT_WIDTH_PX, 440.0);
    assert_eq!(HIFI_MIN_WIDTH_PX, 320.0);
    assert_eq!(HIFI_MAX_WIDTH_PX, 800.0);
    assert_eq!(HIFI_TOP_LEFT_RADIUS_PX, 24.0);
    assert_eq!(clamp_hifi_panel_width(440.0, 1055.0, 955.0, 1495.0), 540.0);
    assert_eq!(clamp_hifi_panel_width(440.0, 1055.0, 1400.0, 1495.0), 320.0);
    assert_eq!(clamp_hifi_panel_width(440.0, 1055.0, 100.0, 1495.0), 800.0);

    let hifi_rect = resolve_hifi_panel_rect(1495.0, 883.0, 500.0);
    assert_eq!(hifi_rect, ShellRect::new(995.0, 40.0, 500.0, 843.0));

    // Preserve M0 `AppShellView::new(&CoreRuntimeInfo)` + public `metrics` + `ShellActions`.
    let runtime = CoreRuntimeInfo {
        app_version: "2.0.0",
        audio_engine_version: "1.4.2",
    };
    let mut shell = AppShellView::new(&runtime);
    assert_eq!(
        shell.metrics.titlebar_height,
        ShellMetrics::default().titlebar_height
    );
    shell.set_viewport_size(1495.0, 883.0);
    assert_eq!(shell.metrics.sidebar_width, gpui::px(236.0));

    let log = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    let shell_with_actions = AppShellView::with_model(
        &runtime,
        ShellViewModel::default(),
        ShellActions::with_handler(move |a| log_cb.lock().unwrap().push(a.clone())),
    );
    shell_with_actions.dispatch_action(&ShellAction::TogglePlayPause);
    assert_eq!(*log.lock().unwrap(), vec![ShellAction::TogglePlayPause]);
}
