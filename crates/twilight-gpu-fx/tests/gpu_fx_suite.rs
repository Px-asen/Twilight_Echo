//! Comprehensive numerical parity and live DX11 GPU shader execution tests
//! for `twilight-gpu-fx`.

use gpui::{
    Bounds, ContentMask, Corners, CustomGpuSurface, Dx11SurfaceContext, Point, ScaledPixels, Size,
};
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Arc;
use twilight_gpu_fx::dx11::OffscreenTarget;
use twilight_gpu_fx::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows_core::Interface;

fn approx_eq(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() <= eps
}

fn make_ctx(
    dx: &Dx11Context,
    rtv: &windows::Win32::Graphics::Direct3D11::ID3D11RenderTargetView,
    backdrop_srv: Option<&windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView>,
    width: u32,
    height: u32,
    radius: f32,
) -> Dx11SurfaceContext {
    let bounds = Bounds {
        origin: Point::new(ScaledPixels(0.0), ScaledPixels(0.0)),
        size: Size::new(ScaledPixels(width as f32), ScaledPixels(height as f32)),
    };
    Dx11SurfaceContext {
        device: dx.device.as_raw(),
        device_context: dx.context.as_raw(),
        render_target_view: rtv.as_raw(),
        depth_stencil_view: std::ptr::null_mut(),
        backdrop_srv: backdrop_srv.map_or(std::ptr::null_mut(), |s| s.as_raw()),
        backdrop_texture: std::ptr::null_mut(),
        viewport_width: width,
        viewport_height: height,
        bounds,
        content_mask: ContentMask { bounds },
        corner_radii: Corners {
            top_left: ScaledPixels(radius),
            top_right: ScaledPixels(radius),
            bottom_right: ScaledPixels(radius),
            bottom_left: ScaledPixels(radius),
        },
        depth: 0.5,
    }
}

#[test]
fn oklab_roundtrip_and_gamut_clip() {
    let samples = [
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.85, 0.22, 0.14],
        [0.12, 0.65, 0.88],
        [0.18, 0.78, 0.34],
        [0.5, 0.5, 0.5],
    ];
    for [r, g, b] in samples {
        let [l, ok_a, ok_b] = srgb_to_oklab(r, g, b);
        let [rr, rg, rb] = oklab_to_gamut_srgb(l, ok_a, ok_b);
        assert!(approx_eq(r, rr, 1e-4), "R mismatch: {r} vs {rr}");
        assert!(approx_eq(g, rg, 1e-4), "G mismatch: {g} vs {rg}");
        assert!(approx_eq(b, rb, 1e-4), "B mismatch: {b} vs {rb}");
    }

    // Extreme out-of-gamut chroma should binary-search safely into [0, 1]^3.
    let [sr, sg, sb] = oklab_to_gamut_srgb(0.65, -0.45, 0.40);
    assert!((0.0..=1.0).contains(&sr));
    assert!((0.0..=1.0).contains(&sg));
    assert!((0.0..=1.0).contains(&sb));
}

#[test]
fn environment_luminance_and_adaptive_tone_flip() {
    assert_eq!(
        resolve_adaptive_glass_tone(0.619, MaterialTone::Light),
        MaterialTone::Light
    );
    assert_eq!(
        resolve_adaptive_glass_tone(ADAPTIVE_TONE_LUMINANCE_THRESHOLD, MaterialTone::Light),
        MaterialTone::Dark
    );
    assert_eq!(
        resolve_adaptive_glass_tone(0.10, MaterialTone::Dark),
        MaterialTone::Dark
    );

    // Striped black & white pixels -> high luminance variance => Busy
    let mut busy_px = Vec::with_capacity(64 * 4);
    for i in 0..64 {
        let c = if i % 2 == 0 { 255u8 } else { 10u8 };
        busy_px.extend_from_slice(&[c, c, c, 255]);
    }
    let env = analyze_liquid_glass_pixels(&busy_px, false);
    assert_eq!(env.context, LiquidGlassContext::Busy);
    assert!(env.variance >= 0.034);
    assert_eq!(env.diffusion_px, 22.0);

    // Pure transparent pixels -> fallback
    let transp = vec![0u8; 16 * 4];
    let fb = analyze_liquid_glass_pixels(&transp, true);
    assert_eq!(fb.context, LiquidGlassContext::Dark);
    assert!(fb.surface_alpha <= 0.42);
}

#[test]
fn liquid_glass_sdf_displacement_and_specular_contracts() {
    clear_glass_raster_caches();

    assert_eq!(LiquidGlassTheme::DEFAULT_LIGHT.displacement_scale, 95.0);
    assert_eq!(LiquidGlassTheme::DEFAULT_DARK.saturation, 155.0);
    assert_eq!(
        LiquidGlassSettings::default().light,
        LiquidGlassTheme::DEFAULT_LIGHT
    );

    let scales = resolve_channel_scales(44.0, 2.0);
    assert!((scales.red - 44.0).abs() < 1e-5);
    assert!(scales.green < scales.red);
    assert!(scales.blue < scales.green);
    assert!(scales.blue >= 0.0);

    let geom = DisplacementGeometry {
        width: 240.0,
        height: 72.0,
        radius: 22.0,
        blur_radius: None,
    };
    let disp = build_displacement_pixels(geom, 2.0).expect("displacement map builds");
    assert!(disp.width > 240 && disp.height > 72);
    // CRITICAL invariant: alpha channel must be opaque 255 everywhere so premultiplication
    // never turns neutral 128 into 0 and displaces the center.
    for px in disp.pixels.chunks_exact(4) {
        assert_eq!(px[3], 255);
    }
    // Center pixel must encode neutral 128 +/- 1
    let cx = (disp.width / 2) as usize;
    let cy = (disp.height / 2) as usize;
    let center_idx = (cy * disp.width as usize + cx) * 4;
    assert!((disp.pixels[center_idx] as i32 - NEUTRAL_BYTE as i32).abs() <= 1);
    assert!((disp.pixels[center_idx + 1] as i32 - NEUTRAL_BYTE as i32).abs() <= 1);

    let spec = build_specular_pixels(geom, DEFAULT_SPECULAR_ANGLE_DEG, 1.0).expect("spec map");
    let spec_center =
        ((spec.height as usize / 2) * spec.width as usize + spec.width as usize / 2) * 4;
    assert_eq!(spec.pixels[spec_center], 255);
    assert_eq!(spec.pixels[spec_center + 3], 0);
    // Pixel (3, 3) is outside the 22px corner arc (`22 - 22/sqrt(2) ~= 6.44`), so it stays 0.
    assert_eq!(spec.pixels[((3 * spec.width as usize) + 3) * 4 + 3], 0);
    // Pixel (6, 6) center (6.5, 6.5) sits right on the 22px corner arc (`22 - 22/sqrt(2) ~= 6.44`),
    // facing the 135-deg top-left light vector (-0.707, -0.707), while bottom-right faces away.
    let tl_rim_alpha = spec.pixels[((6 * spec.width as usize) + 6) * 4 + 3];
    let br_rim_alpha = spec.pixels
        [(((spec.height as usize - 7) * spec.width as usize) + (spec.width as usize - 7)) * 4 + 3];
    let top_edge_alpha = spec.pixels[((spec.width as usize) / 2) * 4 + 3];
    assert!(
        tl_rim_alpha > 120,
        "expected bright rim highlight near TL corner arc (got {tl_rim_alpha})"
    );
    assert!(
        top_edge_alpha > 140,
        "expected bright top-edge rim catch (got {top_edge_alpha})"
    );
    assert!(
        tl_rim_alpha > br_rim_alpha,
        "lit TL corner ({tl_rim_alpha}) should outshine shadow-side BR corner ({br_rim_alpha})"
    );

    // 8-entry LRU displacement cache check
    let cached = get_or_build_displacement_map(geom, 2.0).expect("cached");
    assert_eq!(cached.width, disp.width);
    let ptr_before = Arc::as_ptr(&cached);
    let hit = get_or_build_displacement_map(geom, 2.0).expect("cache hit");
    assert_eq!(ptr_before, Arc::as_ptr(&hit));

    // Pointer elasticity bound
    let ptr_state =
        LiquidGlassPointerState::from_pointer_in_rect(500.0, 200.0, 0.0, 0.0, 200.0, 100.0);
    let shift = ptr_state.elastic_shift_px(100.0);
    assert!((shift[0] - MAX_ELASTIC_SHIFT_PX).abs() < 1e-4);
    assert!((shift[1] - MAX_ELASTIC_SHIFT_PX).abs() < 1e-4);
}

#[test]
fn fluid_cover_mastering_clusters_glare_suppression_and_phase_integrator() {
    clear_fluid_cover_cache();

    // Synthesize 128x128 artwork with 4 vivid quadrants + white glare border + black letterbox
    let size = FLUID_COVER_SIZE as usize;
    let mut art = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let p = (y * size + x) * 4;
            let [r, g, b] = if y < 8 || y >= size - 8 {
                [3, 3, 4] // dead black letterbox bar
            } else if x < 10 || x >= size - 10 {
                [252, 253, 255] // white glare border
            } else if x < size / 2 && y < size / 2 {
                [230, 45, 70] // crimson
            } else if x >= size / 2 && y < size / 2 {
                [35, 130, 240] // cobalt
            } else if x < size / 2 && y >= size / 2 {
                [240, 175, 40] // amber gold
            } else {
                [45, 205, 145] // emerald
            };
            art[p] = r;
            art[p + 1] = g;
            art[p + 2] = b;
            art[p + 3] = 255;
        }
    }

    let mastered =
        master_fluid_cover_pixels(&art, FLUID_COVER_SIZE, FLUID_COVER_SIZE, MaterialTone::Dark)
            .expect("cover mastered");
    assert!(mastered.is_chromatic);
    assert_eq!(mastered.pixels.len(), size * size * 4);
    assert!(mastered.pixels.chunks_exact(4).all(|px| px[3] == 255));
    // Anchor 4 (deep velvet shadow) must stay darker than top bright anchors
    assert!(mastered.anchors_oklab[4][0] < mastered.anchors_oklab[0][0]);
    // White border should be suppressed toward neighboring quadrant colors (not blinding white >= 245)
    let border_px = &mastered.pixels[(32 * size + 4) * 4..(32 * size + 4) * 4 + 4];
    assert!(border_px[0] < 240 || border_px[1] < 240 || border_px[2] < 240);

    // Grayscale artwork detection
    let mut mono = vec![0u8; 64 * 64 * 4];
    for (i, px) in mono.chunks_exact_mut(4).enumerate() {
        let v = ((i * 3) % 220) as u8;
        px[0] = v;
        px[1] = v;
        px[2] = v;
        px[3] = 255;
    }
    let mono_mastered =
        master_fluid_cover_pixels(&mono, 64, 64, MaterialTone::Light).expect("mono");
    assert!(!mono_mastered.is_chromatic);

    // Low-freq spectrum isolation
    let mut spec = vec![0.0f32; 256];
    spec[0] = 0.9; // sub-bass (~47Hz)
    spec[1] = 0.8; // bass (~140Hz)
    spec[40] = 1.0; // ~3.8kHz (must be ignored)
    let bass = extract_low_frequency_energy(&spec, 48_000);
    assert!(bass > 0.7);
    let mut highs_only = vec![0.0f32; 256];
    highs_only[40] = 1.0;
    assert_eq!(extract_low_frequency_energy(&highs_only, 48_000), 0.0);

    // FluidPhaseIntegrator continuous velocity + idle gate
    let mut integrator = FluidPhaseIntegrator::new(0.0, true);
    let st1 = integrator.step(FluidPhaseStepInput {
        dt_seconds: 0.05,
        playing: true,
        speed_multiplier: 1.0,
        tempo_multiplier: 1.0,
        low_freq_energy: 0.85,
        audio_reactive: true,
    });
    assert!(st1.phase > 0.0);
    assert!(st1.swell > 0.1);
    assert!(!integrator.is_idle_settled(true, false));

    for _ in 0..80 {
        integrator.step(FluidPhaseStepInput {
            dt_seconds: 0.08,
            playing: false,
            speed_multiplier: 1.0,
            tempo_multiplier: 1.0,
            low_freq_energy: 0.0,
            audio_reactive: true,
        });
    }
    assert!(integrator.is_idle_settled(false, false));

    // Cover transition sinusoidal curve + interrupt snap
    let cov_a = Arc::new(mastered);
    let cov_b = Arc::new(create_fallback_fluid_cover("#ff44aa", MaterialTone::Dark));
    let mut trans = FluidCoverTransition::new(cov_a);
    trans.set_cover(cov_b.clone(), false);
    assert!(trans.is_transitioning());
    let mid = trans.advance_ms(DEFAULT_TRANSITION_DURATION_MS * 0.5);
    assert!(approx_eq(mid as f64, 0.5, 0.02));
    trans.advance_ms(DEFAULT_TRANSITION_DURATION_MS * 0.6);
    assert!(!trans.is_transitioning());
}

#[test]
fn lyric_spring_cascade_blur_karaoke_and_emphasis() {
    let mut spring = LyricSpring::new(0.0, LYRIC_POS_Y_SPRING);
    spring.set_target_position(100.0, 0.0);
    let mut max_pos = 0.0_f64;
    for _ in 0..150 {
        spring.update(0.016);
        max_pos = max_pos.max(spring.current_position());
    }
    // Underdamped pos_y overshoots target then settles within 0.01
    assert!(
        max_pos > 100.5,
        "expected slight underdamped overshoot: {max_pos}"
    );
    assert!(spring.arrived());

    // Momentum preservation on mid-flight retarget
    let mut mid_spring = LyricSpring::new(0.0, LYRIC_POS_Y_SPRING);
    mid_spring.set_target_position(120.0, 0.0);
    for _ in 0..5 {
        mid_spring.update(0.016);
    }
    let vel_before = mid_spring.current_velocity();
    assert!(vel_before > 10.0);
    mid_spring.set_target_position(200.0, 0.0);
    mid_spring.update(0.001);
    assert!(mid_spring.current_velocity() > 5.0);

    // Delay queue must NOT reset timer when updated during resize
    let mut delayed = LyricSpring::new(0.0, LYRIC_POS_Y_SPRING);
    delayed.set_target_position(80.0, 0.20);
    delayed.update(0.12);
    delayed.set_target_position(90.0, 0.20);
    delayed.update(0.09); // total elapsed = 0.21s > 0.20s -> should now have started!
    assert!(!delayed.has_queued_work());
    assert_eq!(delayed.target_position(), 90.0);

    // Distance blur formula (desktop vs <=1024 narrow)
    assert!(approx_eq(blur_px_for_distance(0, 1440.0, 1.0), 0.35, 1e-6));
    assert!(approx_eq(blur_px_for_distance(0, 1024.0, 1.0), 0.28, 1e-6));
    assert!(approx_eq(blur_px_for_distance(20, 1440.0, 1.0), 4.0, 1e-6));
    assert!(approx_eq(blur_px_for_distance(20, 1440.0, 0.5), 2.0, 1e-6));

    // Layout cascade cap 0.40s & background voice collapse
    let lines: Vec<LyricLayoutLine> = (0..12)
        .map(|i| LyricLayoutLine {
            index: i,
            height: 60.0,
            is_background: i == 3,
        })
        .collect();
    let buffered: HashSet<usize> = [2].into_iter().collect();
    let mut opts = LyricLayoutOptions::defaults(&lines, &buffered, 720.0);
    opts.scroll_to_index = 2;
    let res = compute_lyric_layout(&opts);
    assert_eq!(res.lines[2].blur, 0.0);
    assert_eq!(res.lines[2].scale, LYRIC_SCALE_ACTIVE);
    assert!(res.lines.last().unwrap().delay <= LYRIC_CASCADE_MAX_DELAY + 1e-9);
    assert!(approx_eq(resolve_cascade_speed_factor(50.0), 1.0, 1e-9));

    // Karaoke continuity plan
    let words = [
        KaraokeWordTiming {
            time_sec: 1.0,
            end_time_sec: 1.6,
            width_px: 80.0,
            height_px: 40.0,
            padding_px: 2.0,
        },
        KaraokeWordTiming {
            time_sec: 2.0,
            end_time_sec: 2.8,
            width_px: 100.0,
            height_px: 40.0,
            padding_px: 2.0,
        },
    ];
    let plan0 = build_karaoke_mask_plan(
        &words,
        0,
        1.0,
        2.8,
        LyricDirection::Ltr,
        DEFAULT_WORD_FADE_WIDTH,
    )
    .expect("plan0");
    assert_eq!(plan0.fade_width_px, 20.0);
    assert!(plan0.mask_offset_at_ms(0.0) < 0.0);
    assert!(approx_eq(
        plan0.mask_offset_at_ms(plan0.duration_ms),
        0.0,
        1e-6
    ));

    // Emphasis keyframes (32 frames rising & returning)
    assert!(!should_emphasize_word("hello", 0.5));
    assert!(!should_emphasize_word("extraordinarily", 2.0));
    assert!(should_emphasize_word("shine", 1.8));
    assert!(should_emphasize_word("梦", 1.5));
    let strength = compute_emphasis_strength(2000.0, true);
    let kf = build_emphasis_keyframes(1, 5, strength, LyricVoiceRole::Lead);
    assert_eq!(kf.len(), EMPHASIS_FRAME_COUNT);
    assert!(kf[15].scale > kf[0].scale);
    assert!(kf[31].scale <= 1.002);
}

#[test]
fn mv_sync_and_media_foundation_init() {
    assert!(ensure_media_foundation_started().is_ok());

    let sync = MvSyncController::default();
    assert_eq!(MvDisplayMode::Ambient.video_opacity(), 0.24);
    assert_eq!(MvDisplayMode::Lyrics.video_opacity(), 0.72);
    assert_eq!(MvDisplayMode::Cinema.video_opacity(), 1.0);

    // Muted drift <= 0.09 -> no seek, rate 1.0
    let stable = sync.evaluate(true, false, 1.0, 10.0, false, 9.95, None, false);
    assert!(stable.seek_to_sec.is_none());
    assert_eq!(stable.target_video_rate, 1.0);

    // Muted drift 0.20s -> rate nudge capped +-8%
    let nudge = sync.evaluate(true, false, 1.0, 10.20, false, 10.0, None, false);
    assert!(nudge.seek_to_sec.is_none());
    assert!(nudge.target_video_rate > 1.0 && nudge.target_video_rate <= 1.08);

    // Muted drift > 0.45s -> hard seek
    let seek = sync.evaluate(true, false, 1.0, 11.0, false, 10.0, None, false);
    assert_eq!(seek.seek_to_sec, Some(11.0));

    // Companion audio active: >1.35s seek audio, video avDrift > 0.08 -> +-6%
    let comp_seek = sync.evaluate(true, true, 1.0, 20.0, false, 19.8, Some(18.0), false);
    assert_eq!(comp_seek.companion_seek_to_sec, Some(20.0));
    let comp_nudge = sync.evaluate(true, true, 1.0, 10.0, false, 9.75, Some(10.0), false);
    assert!(comp_nudge.target_video_rate > 1.0 && comp_nudge.target_video_rate <= 1.06);
}

#[test]
fn dx11_gpu_executes_liquid_glass_fluid_lyric_and_mv_shaders() {
    let dx = Dx11Context::new_headless().expect("DX11 headless hardware or WARP context");

    // ------------------------------------------------------------------------
    // 1. Liquid Glass Dual-Kawase Blur + SDF Refraction + RGB Aberration
    // ------------------------------------------------------------------------
    let w = 160u32;
    let h = 96u32;
    let mut stripe_backdrop = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let p = ((y * w + x) * 4) as usize;
            let checker = ((x / 8) + (y / 8)) % 2 == 0;
            stripe_backdrop[p] = if checker { 235 } else { 28 };
            stripe_backdrop[p + 1] = if checker { 95 } else { 185 };
            stripe_backdrop[p + 2] = if checker { 45 } else { 235 };
            stripe_backdrop[p + 3] = 255;
        }
    }
    let (_bg_tex, bg_srv) =
        create_rgba_texture(&dx.device, w, h, &stripe_backdrop).expect("backdrop tex");
    let mut glass_renderer = Dx11LiquidGlassRenderer::new(&dx.device).expect("glass pipeline");

    let mut dummy_rt: Option<OffscreenTarget> = None;
    let dummy =
        OffscreenTarget::ensure(&mut dummy_rt, &dx.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM)
            .expect("dummy rtv")
            .clone();
    let ctx = make_ctx(&dx, &dummy.rtv, Some(&bg_srv), w, h, 22.0);
    let ptr = LiquidGlassPointerState::default();

    let light_tex = glass_renderer
        .render_to_offscreen(
            &dx.context,
            &bg_srv,
            &ctx,
            MaterialTone::Light,
            LiquidGlassTheme::DEFAULT_LIGHT,
            ptr,
        )
        .expect("light liquid glass pass");
    let light_img = dx.readback_rgba(&light_tex).expect("readback light glass");
    // Corner pixel outside rounded rect should stay transparent (`A == 0`)
    assert_eq!(light_img.get_pixel(0, 0).0[3], 0);
    // Center pixel must be opaque (`A == 255`) and non-black
    let light_center = light_img.get_pixel(w / 2, h / 2).0;
    assert_eq!(light_center[3], 255);

    let dark_tex = glass_renderer
        .render_to_offscreen(
            &dx.context,
            &bg_srv,
            &ctx,
            MaterialTone::Dark,
            LiquidGlassTheme::DEFAULT_DARK,
            ptr,
        )
        .expect("dark liquid glass pass");
    let dark_img = dx.readback_rgba(&dark_tex).expect("readback dark glass");
    let light_mean_luma: f64 = light_img
        .pixels()
        .filter(|p| p.0[3] > 200)
        .map(|p| relative_luminance(p.0[0], p.0[1], p.0[2]))
        .sum();
    let dark_mean_luma: f64 = dark_img
        .pixels()
        .filter(|p| p.0[3] > 200)
        .map(|p| relative_luminance(p.0[0], p.0[1], p.0[2]))
        .sum();
    assert!(
        light_mean_luma > dark_mean_luma,
        "Light transmission ({light_mean_luma}) must be brighter than Dark smoked transmission ({dark_mean_luma})"
    );

    // ------------------------------------------------------------------------
    // 2. Apple Music 4-Pass Fluid Cover Backdrop Pipeline
    // ------------------------------------------------------------------------
    let cov_curr = Arc::new(create_fallback_fluid_cover("#e0455a", MaterialTone::Dark));
    let cov_prev = Arc::new(create_fallback_fluid_cover("#3567b5", MaterialTone::Dark));
    let mut fluid_renderer = Dx11FluidBackdropRenderer::new(&dx.device).expect("fluid pipeline");
    let fluid_ctx = make_ctx(&dx, &dummy.rtv, None, w, h, 0.0);

    let f_tex1 = fluid_renderer
        .render_to_offscreen(
            &dx.context,
            &fluid_ctx,
            &cov_prev,
            &cov_curr,
            0.25,
            0.2,
            1.0,
            MaterialTone::Dark,
        )
        .expect("fluid phase 0.25");
    let f_img1 = dx.readback_rgba(&f_tex1).expect("fluid readback 1");

    let f_tex2 = fluid_renderer
        .render_to_offscreen(
            &dx.context,
            &fluid_ctx,
            &cov_prev,
            &cov_curr,
            2.40,
            0.7,
            1.0,
            MaterialTone::Dark,
        )
        .expect("fluid phase 2.40");
    let f_img2 = dx.readback_rgba(&f_tex2).expect("fluid readback 2");

    assert!(f_img1.pixels().all(|p| p.0[3] == 255));
    let non_flat = f_img1.get_pixel(8, 8).0 != f_img1.get_pixel(w - 8, h - 8).0;
    let moved = f_img1.as_raw() != f_img2.as_raw();
    assert!(
        non_flat,
        "fluid backdrop output must contain smooth multi-color gradient"
    );
    assert!(moved, "advancing phase must animate the fluid field");

    // ------------------------------------------------------------------------
    // 3. AMLL Lyric Separable Distance Gaussian Blur + Continuous Karaoke Mask
    // ------------------------------------------------------------------------
    let lw = 128u32;
    let lh = 32u32;
    let mut lyric_src = vec![0u8; (lw * lh * 4) as usize];
    for y in 11..21 {
        for x in 16..112 {
            let p = ((y * lw + x) * 4) as usize;
            lyric_src[p] = 255;
            lyric_src[p + 1] = 255;
            lyric_src[p + 2] = 255;
            lyric_src[p + 3] = 255;
        }
    }
    let mut lyric_fx = Dx11LyricFxRenderer::new(&dx.device).expect("lyric fx pipeline");
    let blurred_tex = lyric_fx
        .blur_lyric_line_rgba(&dx.context, "line-0", lw, lh, &lyric_src, 3.5)
        .expect("lyric blur gpu pass");
    let blurred_img = dx.readback_rgba(&blurred_tex).expect("lyric blur readback");
    // Row 8 was completely empty (`A == 0`) in sharp source; blur at 3.5px must soften into it.
    assert!(
        blurred_img.get_pixel(64, 8).0[3] > 5,
        "blur radius 3.5px must spread glyph halo to adjacent rows"
    );

    let (_word_tex, word_srv) =
        create_rgba_texture(&dx.device, lw, lh, &lyric_src).expect("word srv");
    let mut k_target_slot: Option<OffscreenTarget> = None;
    let k_target = OffscreenTarget::ensure(
        &mut k_target_slot,
        &dx.device,
        lw,
        lh,
        DXGI_FORMAT_B8G8R8A8_UNORM,
    )
    .expect("karaoke target")
    .clone();
    unsafe {
        dx.context
            .ClearRenderTargetView(&k_target.rtv, &[0.0, 0.0, 0.0, 1.0])
    };
    let words = [KaraokeWordTiming {
        time_sec: 0.0,
        end_time_sec: 2.0,
        width_px: lw as f64,
        height_px: lh as f64,
        padding_px: 0.0,
    }];
    let k_plan = build_karaoke_mask_plan(
        &words,
        0,
        0.0,
        2.0,
        LyricDirection::Ltr,
        DEFAULT_WORD_FADE_WIDTH,
    )
    .expect("k plan");
    lyric_fx
        .render_karaoke_word(
            &dx.context,
            &k_target.rtv,
            &word_srv,
            lw,
            lh,
            [0.0, 0.0, lw as f32, lh as f32],
            &k_plan,
            1000.0,
            104.0,
            [1.0, 0.25, 0.25, 1.0],
            [0.4, 0.6, 1.0, 0.6],
            0.12,
        )
        .expect("karaoke pass");
    let k_img = dx
        .readback_rgba(&k_target.texture)
        .expect("karaoke readback");
    let sung_px = k_img.get_pixel(24, 16).0;
    let unsung_px = k_img.get_pixel(104, 16).0;
    assert!(
        sung_px[0] > unsung_px[0],
        "left sung portion should favor warm red tint over right"
    );

    // ------------------------------------------------------------------------
    // 4. MV Video NV12 BT.709 -> RGBA Shader
    // ------------------------------------------------------------------------
    let nv12 = synthesize_test_nv12_frame(128, 64, 0);
    let mut mv_renderer = Dx11MvRenderer::new(&dx.device).expect("mv pipeline");
    let mv_ctx = make_ctx(&dx, &dummy.rtv, None, 128, 64, 0.0);
    let mv_tex = mv_renderer
        .render_to_offscreen(
            &dx.context,
            &mv_ctx,
            &MvDecodedPixels::Nv12(nv12),
            MvDisplayMode::Cinema,
        )
        .expect("mv nv12 pass");
    let mv_img = dx.readback_rgba(&mv_tex).expect("mv readback");
    // Band 0 = white, Band 2 = red, Band 3 = blue
    let white_bar = mv_img.get_pixel(16, 32).0;
    let red_bar = mv_img.get_pixel(80, 32).0;
    let blue_bar = mv_img.get_pixel(112, 32).0;
    assert!(white_bar[0] > 230 && white_bar[1] > 230 && white_bar[2] > 230);
    assert!(red_bar[0] > 200 && red_bar[1] < 40 && red_bar[2] < 40);
    assert!(blue_bar[2] > 200 && blue_bar[0] < 40 && blue_bar[1] < 40);

    // ------------------------------------------------------------------------
    // 5. Polymorphic gpui::CustomGpuSurface Trait Integration
    // ------------------------------------------------------------------------
    let custom_fluid = FluidBackdropSurface::new(FluidBackdropState::default());
    assert!(!custom_fluid.needs_backdrop());
    custom_fluid
        .paint_dx11(&fluid_ctx)
        .expect("CustomGpuSurface fluid paint_dx11");

    let custom_glass = LiquidGlassSurface::new(LiquidGlassSurfaceParams::default());
    assert!(custom_glass.needs_backdrop());
    custom_glass
        .paint_dx11(&ctx)
        .expect("CustomGpuSurface glass paint_dx11");

    let custom_mv = MvVideoSurface::new(MvDisplayMode::Lyrics);
    custom_mv.set_frame(
        Some(MvDecodedPixels::Nv12(synthesize_test_nv12_frame(64, 32, 1))),
        MvDisplayMode::Lyrics,
        false,
    );
    let mv_surface_ctx = Dx11SurfaceContext {
        device_context: dx.context.as_raw(),
        backdrop_texture: std::ptr::null_mut::<c_void>(),
        ..mv_ctx
    };
    custom_mv
        .paint_dx11(&mv_surface_ctx)
        .expect("CustomGpuSurface mv paint_dx11");

    // ------------------------------------------------------------------------
    // 6. gpui::Scene Batch Ordering with PaintSurface (Custom + Nv12Frame)
    // ------------------------------------------------------------------------
    let mut scene = gpui::Scene::default();
    let full_bounds = make_ctx(&dx, &dummy.rtv, None, w, h, 22.0).bounds;
    scene.insert_primitive(gpui::PaintSurface {
        order: 0,
        bounds: full_bounds,
        content_mask: ContentMask {
            bounds: full_bounds,
        },
        corner_radii: Default::default(),
        source: gpui::WindowsSurfaceSource::Custom(Arc::new(FluidBackdropSurface::new(
            FluidBackdropState::default(),
        ))),
    });
    scene.insert_primitive(gpui::PaintSurface {
        order: 0,
        bounds: full_bounds,
        content_mask: ContentMask {
            bounds: full_bounds,
        },
        corner_radii: Corners {
            top_left: ScaledPixels(22.0),
            top_right: ScaledPixels(22.0),
            bottom_right: ScaledPixels(22.0),
            bottom_left: ScaledPixels(22.0),
        },
        source: gpui::WindowsSurfaceSource::Custom(Arc::new(LiquidGlassSurface::new(
            LiquidGlassSurfaceParams::default(),
        ))),
    });
    scene.finish();
    assert_eq!(scene.surfaces.len(), 2);
}
