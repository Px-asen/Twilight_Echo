//! Integration tests for `twilight-ui`: M0 parity, 168-token GPUI resolution, all 7 presets,
//! 7x2 appearance layers + 9-slice math, reactive cover accent, 62x3 Phosphor SVG coverage,
//! Bohr geometry & SmoothedValue physics, 100k-item virtualization, and DX11 GPU surface bridges.

use gpui::{
    Bounds, ContentMask, Corners, CustomGpuSurface, Dx11SurfaceContext, Point, ScaledPixels, Size,
    px,
};
use std::sync::Arc;
use std::time::Instant;
use twilight_gpu_fx::{
    Dx11Context, LYRIC_SCALE_ACTIVE, LYRIC_SCALE_BACKGROUND, LYRIC_SCALE_INACTIVE,
    LYRIC_SCALE_PRESENTED, LiquidGlassPointerState, LyricVoiceRole, MaterialTone, MvDisplayMode,
    MvVideoSurface, dx11::OffscreenTarget,
};
use twilight_theme::{
    APPEARANCE_LAYER_SCOPES, AppearanceLayerScope, BUILT_IN_THEME_PRESET_IDS, BuiltInThemePresetId,
    SkinFrameInsets, THEME_ICON_SLOT_REGISTRY, THEME_TOKEN_DEFINITIONS,
    ThemeAppearanceAccentSource, ThemeIconFamily, ThemeMode, ThemeProfileV2, ThemeSelection,
    ThemeTone, get_built_in_theme_preset,
};
use twilight_ui::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows_core::Interface;

#[test]
fn preserves_m0_exports_and_shell_metrics() {
    let metrics = ShellMetrics::default();
    assert_eq!(metrics.titlebar_height, px(40.0));
    assert_eq!(metrics.playerbar_height, px(80.0));
    assert_eq!(metrics.playerbar_bottom_margin, px(22.0));
    assert_eq!(metrics.sidebar_width, px(240.0));

    let _glass = LiquidGlassProfile::default();
    let overrides = ThemeTokenOverrides::default();
    assert_eq!(overrides.mode, ThemeMode::Dark);
    let _bg = surface_backdrop_color();
}

#[test]
fn resolves_all_168_tokens_across_all_7_presets_and_both_tones() {
    assert_eq!(THEME_TOKEN_DEFINITIONS.len(), 168);
    assert_eq!(BUILT_IN_THEME_PRESET_IDS.len(), 7);

    for &preset_id in BUILT_IN_THEME_PRESET_IDS {
        for (mode, expected_tone) in [
            (ThemeMode::Light, ThemeTone::PureWhite),
            (ThemeMode::Dark, ThemeTone::Dark),
        ] {
            let state =
                ActiveThemeState::from_preset(preset_id, mode, expected_tone == ThemeTone::Dark);
            assert_eq!(state.tone, expected_tone);
            assert_eq!(state.tokens.len(), 168, "missing tokens for {preset_id:?}");

            // Every token definition resolves to a concrete typed value by both ID and CSS variable.
            for def in THEME_TOKEN_DEFINITIONS {
                assert!(
                    state.tokens.get(def.id).is_some(),
                    "missing id {} for {preset_id:?}",
                    def.id
                );
                assert!(
                    state.tokens.get(def.css_variable).is_some(),
                    "missing css var {} for {preset_id:?}",
                    def.css_variable
                );
            }

            // Responsive clamp(224px, 18vw, 260px) evaluation
            assert!(
                (f32::from(state.tokens.length("layout.menuWidth", 800.0)) - 224.0).abs() < 0.1
            );
            assert!(
                (f32::from(state.tokens.length("layout.menuWidth", 1280.0)) - 230.4).abs() < 0.2
            );
            assert!(
                (f32::from(state.tokens.length("layout.menuWidth", 2000.0)) - 260.0).abs() < 0.1
            );

            // Dialog / toast / control / progress metrics resolve cleanly from active preset tokens
            assert!(state.palette.dialog_radius > px(0.0));
            assert!(state.palette.toast_radius > px(0.0));
            assert!(state.palette.search_radius > px(0.0));
            assert!(state.palette.control_radius_md > px(0.0));
            assert!(state.palette.font_size_body >= px(12.0));
            assert!(state.palette.player_progress_height > px(0.0));
        }
    }

    // Verify preset primary colors & shape overrides genuinely diverge across presets.
    let def_state = ActiveThemeState::from_preset(
        BuiltInThemePresetId::TwilightEchoDefault,
        ThemeMode::Light,
        false,
    );
    assert_eq!(def_state.palette.dialog_radius, px(8.0));
    assert_eq!(def_state.palette.toast_radius, px(8.0));
    assert_eq!(def_state.palette.font_size_body, px(14.0));
    assert_eq!(def_state.palette.player_progress_height, px(6.0));
    let aurora_state = ActiveThemeState::from_preset(
        BuiltInThemePresetId::AuroraReference,
        ThemeMode::Light,
        false,
    );
    assert_eq!(aurora_state.palette.dialog_radius, px(14.0));
    assert_eq!(aurora_state.palette.toast_radius, px(10.0));
    assert_ne!(def_state.palette.primary, aurora_state.palette.primary);

    // Verify multi-shadow parsing with inset in Dark default (`playback.cover.shadow`).
    let dark_state = ActiveThemeState::from_preset(
        BuiltInThemePresetId::TwilightEchoDefault,
        ThemeMode::Dark,
        true,
    );
    let cover_shadows = dark_state.tokens.shadows("playback.cover.shadow");
    assert_eq!(cover_shadows.len(), 2);
    assert!(!cover_shadows[0].inset);
    assert!(cover_shadows[1].inset);

    // Multi-stop gradient & easing sampler checks
    let fluid_grad = dark_state
        .tokens
        .gradient("playback.backdrop.fluid")
        .expect("fluid gradient exists");
    assert_eq!(fluid_grad.stops.len(), 5);
    let _bg = fluid_grad.to_gpui_background();
    let ease = dark_state.tokens.easing("motion.enter");
    assert_eq!(ease.sample(0.0), 0.0);
    assert_eq!(ease.sample(1.0), 1.0);
    assert!(ease.sample(0.5) > 0.5);
}

#[test]
fn reactive_cover_accent_updates_palette_and_contrast() {
    let base: ThemeProfileV2 = get_built_in_theme_preset("builtin:twilight-echo-default")
        .expect("builtin preset")
        .clone();
    let mut profile = base;
    profile
        .modes
        .appearance
        .get_or_insert_with(Default::default)
        .accent_source = Some(ThemeAppearanceAccentSource::Cover);

    let mut state = ActiveThemeState::new(
        ThemeSelection::Builtin {
            id: BuiltInThemePresetId::TwilightEchoDefault,
        },
        Some(profile),
        ThemeMode::Dark,
        true,
        Default::default(),
        Default::default(),
        None,
    );
    let original_primary = state.palette.primary;
    state.update_cover_accent(Some("#e11d48"));
    assert_ne!(state.palette.primary, original_primary);
}

#[test]
fn preferred_accent_survives_recomputation_and_follows_the_system_tone() {
    let mut state=ActiveThemeState::default();
    state.preference_accents=Some(["emerald".into(),"violet".into()]);
    state.set_mode(ThemeMode::System,false);
    assert_eq!(state.runtime.tokens["color.primary.500"],"#10b981");
    state.set_mode(ThemeMode::System,true);
    assert_eq!(state.runtime.tokens["color.primary.500"],"#8b5cf6");
    state.recompute();
    assert_eq!(state.runtime.tokens["color.primary.500"],"#8b5cf6");
}

#[test]
fn appearance_layers_resolve_all_7_scopes_x_2_tones_and_9_slice_insets() {
    assert_eq!(APPEARANCE_LAYER_SCOPES.len(), 7);
    let mut state = ActiveThemeState::default();
    if let Some(pair) = state
        .appearance_layers
        .scopes
        .get_mut(&AppearanceLayerScope::PlayerBar)
    {
        pair.dark.body.enabled = true;
        pair.dark.body.color = "#101828".to_string();
        pair.dark.body.opacity = 50.0;
        pair.dark.effect.enabled = true;
        pair.dark.effect.blur = 20.0;
        pair.dark.effect.spread = 8.0;
        pair.dark.skin.enabled = true;
        pair.dark.skin.image = "theme-asset://test/frame.png".to_string();
        pair.dark.skin.frame = SkinFrameInsets {
            top: 25.0,
            right: 60.0, // clamped to 45%
            bottom: 10.0,
            left: 15.0,
        };
    }

    for &scope in APPEARANCE_LAYER_SCOPES {
        state.set_mode(ThemeMode::Dark, true);
        let dark_layer = state.layer_for(scope);
        assert_eq!(dark_layer.scope, scope);

        state.set_mode(ThemeMode::Light, false);
        let light_layer = state.layer_for(scope);
        assert_eq!(light_layer.scope, scope);
    }

    state.set_mode(ThemeMode::Dark, true);
    let playbar = state.layer_for(AppearanceLayerScope::PlayerBar);
    assert!(playbar.body_fill.is_some());
    assert!((playbar.body_fill.unwrap().a - 0.5).abs() < 0.02);
    assert!(playbar.effect_shadow.is_some());
    let px_insets = playbar.skin_frame_pixels(400.0, 200.0);
    assert!((px_insets[0] - 50.0).abs() < 1e-4);
    assert!((px_insets[1] - 180.0).abs() < 1e-4);
    assert!((px_insets[2] - 20.0).abs() < 1e-4);
    assert!((px_insets[3] - 60.0).abs() < 1e-4);
}

#[test]
fn all_62_icon_slots_have_valid_vectors_in_all_3_families() {
    assert_eq!(THEME_ICON_SLOT_REGISTRY.len(), 62);
    for info in THEME_ICON_SLOT_REGISTRY {
        for family in [
            ThemeIconFamily::Outline,
            ThemeIconFamily::Rounded,
            ThemeIconFamily::Filled,
        ] {
            let bytes = theme_icon_svg(info.slot, family);
            let text = std::str::from_utf8(bytes).expect("valid utf8 svg");
            assert!(
                text.starts_with("<svg ")
                    && text.contains("viewBox=\"0 0 1024 1024\"")
                    && text.contains("<path d=\""),
                "invalid SVG for {:?} / {family:?}",
                info.slot
            );
        }
    }

    // Check data URI decoders
    let svg_data = "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%3E%3C%2Fsvg%3E";
    let (fmt, raw) = decode_data_uri_asset(svg_data).expect("decode uri svg");
    assert_eq!(fmt, gpui::ImageFormat::Svg);
    assert!(String::from_utf8(raw).unwrap().contains("<svg "));

    // Verify upgraded PlayerBar & QueueDrawer icons differ cleanly from generic defaults.
    let play_svg = std::str::from_utf8(theme_icon_svg(
        twilight_theme::ThemeIconSlot::PlaybackPlay,
        ThemeIconFamily::Outline,
    ))
    .unwrap();
    assert!(play_svg.contains("M266 880"));
    let hifi_svg = std::str::from_utf8(theme_icon_svg(
        twilight_theme::ThemeIconSlot::PlaybackEqualizer,
        ThemeIconFamily::Outline,
    ))
    .unwrap();
    assert!(hifi_svg.contains("fill-rule=\"evenodd\""));
    // SongList uses the registered speaker icon; the selected theme family
    // must survive instead of being replaced by a fixed equalizer glyph.
    assert_eq!(twilight_theme::ThemeIconSlot::LibraryPlaying.info().phosphor_glyph,"speaker-high");
    for family in [ThemeIconFamily::Outline,ThemeIconFamily::Rounded,ThemeIconFamily::Filled] {
        assert_eq!(theme_icon_svg(twilight_theme::ThemeIconSlot::LibraryPlaying,family),
            twilight_ui::icons::phosphor_glyph_svg("speaker-high",family).expect("registered speaker vector"));
    }

    // Verify local filesystem & file:/// URI resolution routes to Resource::Path instead of Embedded.
    match resolve_image_source("file:///D:/Music/cover%2001.png") {
        gpui::ImageSource::Resource(gpui::Resource::Path(p)) => {
            assert_eq!(p.to_string_lossy(), "D:/Music/cover 01.png");
        }
        _ => panic!("expected Resource::Path for file:///"),
    }
    match resolve_image_source(r"C:\Users\test-user\cover.png") {
        gpui::ImageSource::Resource(gpui::Resource::Path(p)) => {
            assert_eq!(p.to_string_lossy(), r"C:\Users\test-user\cover.png");
        }
        _ => panic!("expected Resource::Path for disk path"),
    }
    assert!(matches!(
        resolve_image_source("theme-asset://pkg/icon.png"),
        gpui::ImageSource::Resource(gpui::Resource::Uri(_))
    ));
}

#[test]
fn bohr_control_metrics_range_normalization_and_smoothed_value_physics() {
    assert_eq!(BohrButtonSize::Sm.height(), px(28.0));
    assert_eq!(BohrButtonSize::Md.height(), px(34.0));
    assert_eq!(BohrButtonSize::Field.height(), px(36.0));
    assert_eq!(BohrButtonSize::Lg.height(), px(40.0));
    assert_eq!(BohrButtonSize::Pill.radius(px(10.0)), px(999.0));

    assert_eq!(
        BohrSwitchSize::Md.dimensions(),
        (40.0, 22.0, 3.0, 16.0, 18.0)
    );
    assert_eq!(
        BohrSwitchSize::Lg.dimensions(),
        (48.0, 28.0, 4.0, 20.0, 20.0)
    );

    assert_eq!(normalize_range_value(12.37, 0.0, 100.0, 0.5), 12.5);
    assert_eq!(normalize_range_value(150.0, -12.0, 12.0, 0.1), 12.0);
    assert_eq!(step_precision(0.05), 2);
    assert!((range_value_to_ratio(50.0, 0.0, 200.0) - 0.25).abs() < 1e-9);
    assert_eq!(ratio_to_range_value(0.5, -10.0, 10.0, 0.5), 0.0);

    // SmoothedValue: tau=160ms exponential decay & 2.5% snap threshold
    let mut sv = SmoothedValue::for_progress(10.0);
    sv.set_target(11.0, true);
    assert!(sv.is_settling());
    let still_moving = sv.step(160.0, true);
    assert!(still_moving);
    // At dt = tau, should close (1 - 1/e) ≈ 63.212% of the 1.0 gap
    assert!((sv.value() - (10.0 + (1.0 - (-1.0_f64).exp()))).abs() < 1e-6);

    // Jump > 2.5% snaps instantly
    sv.set_target(40.0, true);
    assert!(!sv.is_settling());
    assert_eq!(sv.value(), 40.0);

    // Reduced motion snaps immediately
    sv.set_target(41.0, false);
    assert_eq!(sv.value(), 41.0);

    // Scrollbar math
    assert_eq!(compute_scrollbar_thumb(400.0, 400.0, 0.0, 24.0), None);
    let (top, h) = compute_scrollbar_thumb(400.0, 2000.0, 800.0, 24.0).expect("thumb visible");
    assert!((h - 80.0).abs() < 1e-4);
    assert!((top - 160.0).abs() < 1e-4);
}

#[test]
fn virtualization_handles_100k_items_in_constant_time() {
    let range = compute_virtual_table_range(100_000, 2_500_000.0, 720.0, 0.0, 56.0, 6);
    assert!(range.end > range.start);
    assert!(range.end <= 100_000);
    assert!(range.end - range.start <= 30);
    assert!((range.total_height_px - 5_600_000.0).abs() < 1.0);

    let center_scroll = scroll_top_for_centered_index(50_000, 100_000, 720.0, 120.0, 56.0);
    assert!((center_scroll - (120.0 + 50_000.0 * 56.0 - (720.0 - 56.0) * 0.5)).abs() < 1.0);

    // Responsive grid metrics
    assert_eq!(resolve_grid_layout_metrics(600.0).min_column_width, 128.0);
    assert_eq!(resolve_grid_layout_metrics(800.0).min_column_width, 160.0);
    assert_eq!(resolve_grid_layout_metrics(1280.0).min_column_width, 192.0);
    let cols = estimate_grid_columns(1000.0, 1280.0);
    assert!(cols >= 4);
    let grid = compute_virtual_grid_range(100_000, 0.0, 800.0, 0.0, cols, 260.0, 2);
    assert_eq!(grid.start_item, 0);
    assert!(grid.end_item < 100);

    // Prefix offset index over 100k variable rows builds and queries rapidly
    let heights = vec![54.0_f32; 100_000];
    let t0 = Instant::now();
    let index = PrefixOffsetIndex::from_heights(&heights);
    let visible = index.visible_range(2_700_000.0, 600.0, 4);
    assert!(t0.elapsed().as_millis() < 50);
    assert!(visible.start <= 50_000 && visible.end >= 50_010);
}

#[test]
fn lyric_fx_line_physics_and_dx11_surface_rendering() {
    // AMLL physics & scale/blur curve
    let active_line = LyricFxLine::new("Active line").state(LyricLineState::Singing);
    assert_eq!(active_line.resolved_blur_px(), 0.0);
    assert_eq!(active_line.resolved_scale_percent(), LYRIC_SCALE_ACTIVE);

    let presented_line = LyricFxLine::new("Presented").state(LyricLineState::Presented);
    assert_eq!(
        presented_line.resolved_scale_percent(),
        LYRIC_SCALE_PRESENTED
    );

    let bg_line = LyricFxLine::new("Harmony")
        .voice_role(LyricVoiceRole::Background)
        .state(LyricLineState::Future)
        .distance(3, 1280.0, 1.0);
    assert_eq!(bg_line.resolved_scale_percent(), LYRIC_SCALE_BACKGROUND);
    assert!(bg_line.resolved_blur_px() > 0.0);

    let idle_line = LyricFxLine::new("Inactive").state(LyricLineState::Past);
    assert_eq!(idle_line.resolved_scale_percent(), LYRIC_SCALE_INACTIVE);

    let mut springs = LyricLineSprings::new(0.0, false);
    springs.set_targets(120.0, LYRIC_SCALE_ACTIVE, LYRIC_SCALE_BACKGROUND, 0.0);
    for _ in 0..300 {
        if !springs.step(1.0 / 60.0) {
            break;
        }
    }
    assert!(springs.arrived());

    // MvVideoSurface + LiquidGlassSurface bridging
    let mv_surface = Arc::new(MvVideoSurface::new(MvDisplayMode::Ambient));
    let _mv_view = MvVideoView::new(mv_surface);

    let theme = ActiveThemeState::default();
    let lg_params = theme.liquid_glass_surface_params(
        LiquidGlassPointerState::from_pointer_in_rect(100.0, 40.0, 0.0, 0.0, 400.0, 80.0),
        Some(0.25),
    );
    assert_eq!(lg_params.app_tone, MaterialTone::Dark);

    // Live DX11 offscreen render test for `LyricFxLineSurface`
    let dx = Dx11Context::new_headless().expect("headless dx11 device");
    let mut target: Option<OffscreenTarget> = None;
    let out = OffscreenTarget::ensure(&mut target, &dx.device, 128, 32, DXGI_FORMAT_B8G8R8A8_UNORM)
        .expect("offscreen rtv")
        .clone();
    let clear = [0.0f32, 0.0, 0.0, 0.0];
    // SAFETY: Valid RTV from `OffscreenTarget`.
    unsafe { dx.context.ClearRenderTargetView(&out.rtv, &clear) };

    let mut rgba = vec![0u8; 128 * 32 * 4];
    for y in 8..24 {
        for x in 16..112 {
            let idx = (y * 128 + x) * 4;
            rgba[idx] = 255;
            rgba[idx + 1] = 255;
            rgba[idx + 2] = 255;
            rgba[idx + 3] = 255;
        }
    }
    let lyric_surf = LyricFxLineSurface::new(LyricFxLineSurfaceState {
        bitmap: Some(LyricWordGpuBitmap {
            cache_key: "test-line".to_string(),
            width: 128,
            height: 32,
            rgba_pixels: Arc::from(rgba),
        }),
        blur_px: 1.5,
        karaoke_plan: None,
        elapsed_ms: 0.0,
        scale_percent: LYRIC_SCALE_ACTIVE,
        sung_color: [1.0, 0.5, 0.25, 1.0],
        unsung_color: [1.0, 0.5, 0.25, 1.0],
        glow_alpha: 0.0,
    });
    assert!(!lyric_surf.needs_backdrop());
    let bounds = Bounds {
        origin: Point::new(ScaledPixels(0.0), ScaledPixels(0.0)),
        size: Size::new(ScaledPixels(128.0), ScaledPixels(32.0)),
    };
    let dx_ctx = Dx11SurfaceContext {
        device: dx.device.as_raw(),
        device_context: dx.context.as_raw(),
        render_target_view: out.rtv.as_raw(),
        depth_stencil_view: std::ptr::null_mut(),
        backdrop_srv: std::ptr::null_mut(),
        backdrop_texture: std::ptr::null_mut(),
        backdrop_frame_id: 0,
        viewport_width: 128,
        viewport_height: 32,
        bounds,
        content_mask: ContentMask { bounds },
        corner_radii: Corners::default(),
        depth: 0.0,
    };
    lyric_surf.paint_dx11(&dx_ctx).expect("dx11 lyric render");
    let img = dx.readback_rgba(&out.texture).expect("readback");
    let center = img.get_pixel(64, 16).0;
    assert!(
        center[0] > 180 && center[3] > 200,
        "rendered lyric pixel missing: {center:?}"
    );
}

#[test]
fn css_parser_edge_cases_and_component_builders() {
    assert!(parse_css_shadows("none").is_empty());
    let parsed_shadow =
        parse_css_shadows("0 12px 32px rgba(15, 23, 42, 0.2), inset 0 0 0 1px #ffffff");
    assert_eq!(parsed_shadow.len(), 2);
    assert!(parsed_shadow[1].inset);

    let filter = parse_css_filter("blur(58px) saturate(1.22) brightness(0.52)");
    assert!((filter.blur_px - 58.0).abs() < 1e-4);
    assert!((filter.saturate - 1.22).abs() < 1e-4);
    assert!((filter.brightness - 0.52).abs() < 1e-4);

    let grad = parse_css_gradient("linear-gradient(to right, #ff0000 0%, #0000ff 100%)").unwrap();
    assert_eq!(grad.angle_deg, 90.0);
    let mid: gpui::Rgba = grad.sample(0.5).into();
    assert!((mid.r - 0.5).abs() < 0.05 && (mid.b - 0.5).abs() < 0.05);

    let range = EditableRangeValue::new("eq-gain", 3.46, -12.0, 12.0)
        .step(0.1)
        .suffix(" dB");
    assert_eq!(range.format_display(), "3.5 dB");

    // Verify all component builders construct cleanly
    let _btn = BohrButton::new("play-btn", "Play").variant(BohrButtonVariant::Primary);
    let _ib = BohrIconButton::new("icon-btn", twilight_theme::ThemeIconSlot::PlaybackPlay);
    let _sw = BohrSwitch::new("sw", true).size(BohrSwitchSize::Lg);
    let _slider = BohrSlider::new("vol", 60.0, 0.0, 100.0);
    let _scrub = ProgressScrubBar::new("scrub", 42.0).ab_loop(Some((10.0, 80.0)));
    let _search = SearchField::new("search", "Twilight");
    let _sel = BohrSelect::new(
        "sel",
        "opt1",
        vec![
            SelectOption::new("opt1", "Default"),
            SelectOption::new("opt2", "Aurora"),
        ],
    );
    let _badge = ExplicitBadge::new();
    let _cover = CoverImg::new(None, px(52.0), px(10.0)).hover_scale(true, true);
    let _dialog = ModalDialogShell::new("dlg").title("Import Tracks");
    let _toast = ToastBanner::new("toast", "Ready").kind(ToastKind::Success);
    let _ctx = ContextMenuOverlay::new(
        "ctx",
        vec![
            ContextMenuEntry::action("play", "Play Now")
                .with_icon(twilight_theme::ThemeIconSlot::PlaybackPlay),
            ContextMenuEntry::Separator,
        ],
    );
    let _vt = VirtualTable::new("vt", 100_000, |_, _, _| Vec::<gpui::Div>::new());
    let _vg = VirtualGrid::new("vg", 100_000, 4, |_, _, _| gpui::div());
}
