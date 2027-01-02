//! Comprehensive numerical parity and live DX11 GPU shader execution tests
//! for `twilight-gpu-fx`.

#[cfg(windows)]
use gpui::{
    Bounds, ContentMask, Corners, CustomGpuSurface, Dx11SurfaceContext, Point, ScaledPixels, Size,
};
use std::collections::HashSet;
#[cfg(windows)]
use std::ffi::c_void;
use std::sync::Arc;
#[cfg(windows)]
use twilight_gpu_fx::dx11::OffscreenTarget;
use twilight_gpu_fx::*;
#[cfg(windows)]
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
#[cfg(windows)]
use windows_core::Interface;

fn approx_eq(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() <= eps
}

#[cfg(windows)]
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
        backdrop_frame_id: 0,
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

#[cfg(windows)]
#[path = "support/mv_fixture.rs"]
mod mv_fixture;

#[cfg(unix)]
#[test]
fn movie_stream_decodes_short_reads_seeks_and_drains_b_frames() -> anyhow::Result<()> {
    use std::{io::Read, process::Command};
    struct Clip(Vec<u8>);
    impl MvReadAt for Clip {
        fn byte_len(&self) -> u64 { self.0.len() as u64 }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(997);
            self.0.get(offset as usize..).unwrap_or_default().read(&mut buf[..n])
        }
    }
    let film = Command::new("ffmpeg").args([
        "-loglevel", "error", "-f", "lavfi", "-i", "color=c=red:s=96x54:r=24:d=2",
        "-f", "lavfi", "-i", "color=c=blue:s=96x54:r=24:d=2", "-filter_complex", "concat=n=2:v=1:a=0",
        "-c:v", "libx264", "-g", "24", "-bf", "3", "-movflags", "frag_keyframe+empty_moov", "-f", "mp4", "pipe:1",
    ]).output()?;
    anyhow::ensure!(film.status.success(), "{}", String::from_utf8_lossy(&film.stderr));
    let source = Arc::new(Clip(film.stdout));
    let mut decoder = MvVideoDecoder::open_stream(source.clone(), None)?;
    let mut count = 0;
    while decoder.decode_next_frame()?.is_some() { count += 1; }
    assert_eq!(count, 96);
    let mut cursor = MvFrameCursor::new(MvVideoDecoder::open_stream(source, None)?);
    let mut first = None;
    for time in [0.5, 0.5, 3.0, 1.2] {
        let frame = cursor.frame_at(time)?.expect("video picture");
        assert!((frame.pts_seconds - time).abs() < 0.043, "{time}: {}", frame.pts_seconds);
        let MvDecodedPixels::Rgba(f) = &frame.pixels else {panic!("expected BGRA")};
        assert!(f.is_bgra);
        assert!(f.pixels[if time > 2. {0} else {2}] > 230);
        if time == 0.5 {
            assert!(Arc::ptr_eq(first.get_or_insert_with(|| f.pixels.clone()), &f.pixels));
        }
    }
    Ok(())
}

/// Decode an actual H.264 movie off the creating thread, then read the GPUI shader's
/// pixels. A timestamp-only check cannot distinguish a proper seek from a frozen frame.
#[cfg(windows)]
#[test]
fn movie_follows_clock_and_renders_the_correct_film_frame() -> anyhow::Result<()> {
    let tmp = std::env::temp_dir().join(format!(
        "twilight-mv-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&tmp)?;
    let path = tmp.join("film.mp4");
    let result = (|| -> anyhow::Result<()> {
        mv_fixture::clip(&path)?;
        struct Clip(Vec<u8>);
        impl MvReadAt for Clip {
            fn byte_len(&self) -> u64 {
                self.0.len() as u64
            }
            fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
                use std::io::Read;
                // Force the adapter to handle legitimate partial reads.
                let max = buf.len().min(997);
                self.0
                    .get(offset as usize..)
                    .unwrap_or_default()
                    .read(&mut buf[..max])
            }
        }
        let bytes = Clip(std::fs::read(&path)?);
        let frames = std::thread::spawn(move || -> anyhow::Result<_> {
            let mut cursor =
                MvFrameCursor::new(MvVideoDecoder::open_stream(Arc::new(bytes), None)?);
            assert!((cursor.duration_seconds() - 8.).abs() < 0.15);
            let mut frames = Vec::new();
            for time in [1., 1., 5., 1.5, 1.55] {
                let frame = cursor.frame_at(time)?.expect("movie picture").clone();
                assert!(
                    frame.pts_seconds <= time + 0.000_001 && time - frame.pts_seconds < 0.045,
                    "{time}: {}",
                    frame.pts_seconds
                );
                frames.push(frame);
            }
            if let (Some(a), Some(b)) = (frames[0].pixels.nv12(), frames[1].pixels.nv12()) {
                assert!(
                    Arc::ptr_eq(&a.y_plane, &b.y_plane),
                    "frozen clock decoded a second sample"
                );
            } else if let (MvDecodedPixels::Rgba(a), MvDecodedPixels::Rgba(b)) =
                (&frames[0].pixels, &frames[1].pixels)
            {
                assert!(Arc::ptr_eq(&a.pixels, &b.pixels));
            } else {
                panic!("format changed at rest");
            }
            Ok(frames)
        })
        .join()
        .expect("decoder thread")?;
        let dx = Dx11Context::new_headless()?;
        let mut target = None;
        let target = OffscreenTarget::ensure(
            &mut target,
            &dx.device,
            160,
            160,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?;
        let ctx = make_ctx(&dx, &target.rtv, None, 160, 160, 0.);
        let mut renderer = Dx11MvRenderer::new(&dx.device)?;
        for (i, frame) in frames.iter().enumerate() {
            let image = renderer.render_to_offscreen(
                &dx.context,
                &ctx,
                &frame.pixels,
                MvDisplayMode::Cinema,
            )?;
            let pixels = dx.readback_rgba(&image)?;
            let c = pixels.get_pixel(80, 80).0;
            assert_eq!(pixels.get_pixel(80, 20).0, [0, 0, 0, 255]);
            if i == 2 {
                // Reference player: SMPTE170M matrix, primaries and video range.
                let expected=[65u8,165,221];
                assert!(c[..3].iter().zip(expected).all(|(&channel,v)|channel.abs_diff(v)<=4),"incorrect SD film color: {c:?}");
            } else {
                assert!(
                    i16::from(c[0]) - i16::from(c[2]) > 90,
                    "expected warm half: {c:?}"
                );
            }
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(tmp.join("film.mp4"));
    let _ = std::fs::remove_dir(tmp);
    result
}

/// Decoded H.264 pictures carry padding rows below the film. Shown, they are a green
/// edge that flickers with whatever the decoder left there.
#[cfg(windows)]
#[test]
fn movie_padding_rows_never_reach_the_picture() -> anyhow::Result<()> {
    struct Film(std::path::PathBuf);
    impl Drop for Film {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let film = Film(std::env::temp_dir().join(format!("twilight-mv-padding-{}.mp4", std::process::id())));
    let _ = std::fs::remove_file(&film.0);
    mv_fixture::clip_sized(&film.0, 320, 180)?;
    let mut decoder = MvVideoDecoder::open(film.0.to_str().unwrap(), None)?;
    assert_eq!((decoder.width, decoder.height), (320, 180));
    let dx = Dx11Context::new_headless()?;
    let mut target = None;
    let target = OffscreenTarget::ensure(&mut target, &dx.device, 320, 180, DXGI_FORMAT_B8G8R8A8_UNORM)?;
    let ctx = make_ctx(&dx, &target.rtv, None, 320, 180, 0.);
    let mut renderer = Dx11MvRenderer::new(&dx.device)?;
    let mut count = 0;
    while let Some(frame) = decoder.decode_next_frame()? {
        let picture = frame.pixels.nv12().expect("NV12 picture");
        assert_eq!((decoder.width, decoder.height), (320, 180));
        assert_eq!((picture.width, picture.height), (320, 180));
        assert_eq!(picture.y_plane.len(), 320 * 180);
        assert_eq!(picture.uv_plane.len(), 320 * 90);
        if count % 24 == 0 {
            let image = renderer.render_to_offscreen(&dx.context, &ctx, &frame.pixels, MvDisplayMode::Cinema)?;
            let pixels = dx.readback_rgba(&image)?;
            for x in (0..320).step_by(16) {
                let [edge, inside] = [179, 174].map(|y| pixels.get_pixel(x, y).0);
                assert!(
                    edge.iter().zip(inside).all(|(a, b)| a.abs_diff(b) < 24),
                    "frame {count}, x {x}: bottom edge {edge:?}, picture {inside:?}"
                );
            }
        }
        count += 1;
    }
    assert!(count > 100);
    Ok(())
}

#[cfg(windows)]
#[test]
fn stage_handoff_scales_and_fades_the_composited_image() -> anyhow::Result<()> {
    use twilight_gpu_fx::stage_handoff::{HandoffCache, HandoffSurface};
    let dx = Dx11Context::new_headless()?;
    let (w, h) = (100, 80);
    let pixels = (0..h)
        .flat_map(|y| {
            (0..w).flat_map(move |x| {
                if x >= 50 && y >= 40 {
                    [220u8, 120, 80, 255]
                } else {
                    [30, 50, 90, 255]
                }
            })
        })
        .collect::<Vec<_>>();
    let (_texture, source) = create_rgba_texture(&dx.device, w, h, &pixels)?;
    let mut slot = None;
    let output = OffscreenTarget::ensure(&mut slot, &dx.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM)?;
    let ctx = make_ctx(&dx, &output.rtv, Some(&source), w, h, 0.);
    let s = HandoffSurface {
        cache: HandoffCache::default(),
        zoom: 0.8,
        offset_px: 8.,
        opacity: 0.5,
        background: 0x14283c,
    };
    s.paint_dx11(&ctx)?;
    let img = dx.readback_rgba(&output.texture)?;
    assert_eq!(img.get_pixel(5, 5).0, [20, 40, 60, 255]);
    assert_eq!(img.get_pixel(75, 46).0, [25, 45, 75, 255]);
    assert_eq!(img.get_pixel(75, 50).0, [120, 80, 70, 255]);
    Ok(())
}

#[cfg(windows)]
#[test]
fn neutral_backdrop_blur_respects_clip_and_preserves_colour_and_alpha() -> anyhow::Result<()> {
    use twilight_gpu_fx::backdrop_blur::{BackdropBlurCache, BackdropBlurSurface};

    let dx = Dx11Context::new_headless()?;
    let (w, h) = (96, 72);
    let dark = [24, 42, 60, 160];
    let light = [120, 102, 84, 160];
    let pixels: Vec<_> = (0..h)
        .flat_map(|y| (0..w).flat_map(move |x| if x >= 48 && y >= 36 { light } else { dark }))
        .collect();
    let (_texture, source) = create_rgba_texture(&dx.device, w, h, &pixels)?;
    let mut slot = None;
    let output = OffscreenTarget::ensure(&mut slot, &dx.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM)?;
    // SAFETY: same-device live RTV; make pixels untouched by the surface distinguishable.
    unsafe { dx.context.ClearRenderTargetView(&output.rtv, &[0.; 4]) };
    let mut ctx = make_ctx(&dx, &output.rtv, Some(&source), w, h, 0.);
    ctx.bounds.origin.x = ScaledPixels(8.);
    ctx.content_mask.bounds.origin.y = ScaledPixels(10.);
    let fx = BackdropBlurSurface::new(4., BackdropBlurCache::default());
    assert!(fx.is_optional() && fx.needs_backdrop());
    fx.paint_dx11(&ctx)?;
    let img = dx.readback_rgba(&output.texture)?;
    assert_eq!(img.get_pixel(7, 30).0, [0; 4]); // outside element
    assert_eq!(img.get_pixel(50, 9).0, [0; 4]); // outside content mask
    assert_eq!(img.get_pixel(22, 27).0, dark); // constant areas must not change hue or alpha
    assert_eq!(img.get_pixel(80, 60).0, light);
    // Both horizontal and vertical edges diffuse outward, and remain monotonic.
    for (outer, near, inner) in [
        ((42, 60), (46, 60), (50, 60)),
        ((76, 30), (76, 34), (76, 38)),
    ] {
        let red = |(x, y)| img.get_pixel(x, y).0[0];
        assert!(dark[0] < red(outer) && red(outer) < red(near));
        assert!(red(near) < red(inner) && red(inner) < light[0]);
        assert_eq!(img.get_pixel(near.0, near.1).0[3], 160);
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn player_bar_backdrop_blur_smooths_cover_edges_and_fine_detail() -> anyhow::Result<()> {
    use twilight_gpu_fx::backdrop_blur::{BackdropBlurCache, BackdropBlurSurface};

    let dx = Dx11Context::new_headless()?;
    let (w, h) = (513, 385);
    let (cx, cy) = (w / 2, h / 2);
    // Separate X/Y edges and a fine stripe pattern in the three colour channels.
    let pixels = image::RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba([
            if x >= cx { 255 } else { 0 },
            if y >= cy { 255 } else { 0 },
            if x % 6 < 3 { 255 } else { 0 },
            255,
        ])
    });
    let (_texture, source) = create_rgba_texture(&dx.device, w, h, &pixels)?;
    let mut slot = None;
    let output = OffscreenTarget::ensure(&mut slot, &dx.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM)?;
    let ctx = make_ctx(&dx, &output.rtv, Some(&source), w, h, 0.);
    let cache = BackdropBlurCache::default();
    // Standard bar at 100% and 150% DPI.
    for sigma in [24u32, 36] {
        BackdropBlurSurface::new(sigma as f32, cache.clone()).paint_dx11(&ctx)?;
        let img = dx.readback_rgba(&output.texture)?;
        for (axis, center) in [cx, cy].into_iter().enumerate() {
            let edge = |p| match axis {
                0 => img.get_pixel(p, cy)[0],
                _ => img.get_pixel(cx, p)[1],
            };
            let jump = (center - 2 * sigma..center + 2 * sigma)
                .map(|p| edge(p).abs_diff(edge(p + 1)))
                .max()
                .unwrap();
            assert!(jump <= 6, "sigma {sigma}, axis {axis}: edge jumps by {jump}");
            // A Gaussian step reaches 16% and 84% at one sigma on either side.
            assert!(edge(center - sigma).abs_diff(40) <= 5);
            assert!(edge(center + sigma).abs_diff(215) <= 5);
        }
        for x in cx - 2 * sigma..=cx + 2 * sigma {
            let b = img.get_pixel(x, cy)[2];
            assert!(
                b.abs_diff(128) <= 3,
                "sigma {sigma}: residual stripe at {x}: {b}"
            );
        }
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn backdrop_blur_only_extends_row_edges_when_requested() -> anyhow::Result<()> {
    use twilight_gpu_fx::backdrop_blur::{BackdropBlurCache, BackdropBlurSurface};

    let dx = Dx11Context::new_headless()?;
    let (w, h) = (151, 109);
    let row = [20, 40, 60, 160];
    let pixels = image::RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba(if (13..138).contains(&x) && (43..66).contains(&y) {
            row
        } else {
            [220, 240, 250, 255]
        })
    });
    let (_texture, source) = create_rgba_texture(&dx.device, w, h, &pixels)?;
    let mut slot = None;
    let output = OffscreenTarget::ensure(&mut slot, &dx.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM)?;
    let mut ctx = make_ctx(&dx, &output.rtv, Some(&source), w, h, 0.);
    ctx.bounds.origin = Point::new(ScaledPixels(13.), ScaledPixels(43.));
    ctx.bounds.size = Size::new(ScaledPixels(125.), ScaledPixels(23.));
    let cache = BackdropBlurCache::default();
    BackdropBlurSurface::new(18., cache.clone()).paint_dx11(&ctx)?;
    let glass = dx.readback_rgba(&output.texture)?;
    assert!(glass.get_pixel(75, 54)[0] > 100);
    BackdropBlurSurface::new(18., cache)
        .clamp_to_bounds(true)
        .paint_dx11(&ctx)?;
    let isolated = dx.readback_rgba(&output.texture)?;
    for (x, y) in [(13, 43), (75, 54), (137, 65)] {
        assert_eq!(isolated.get_pixel(x, y).0, row);
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn rounded_backdrop_filter_keeps_corners_clear_and_saturates_even_with_zero_blur()
-> anyhow::Result<()> {
    use twilight_gpu_fx::backdrop_blur::{BackdropBlurCache, BackdropBlurSurface};
    let dx = Dx11Context::new_headless()?;
    let (w, h) = (60, 30);
    let pixels = [130, 80, 50, 200].repeat((w * h) as usize);
    let (_texture, source) = create_rgba_texture(&dx.device, w, h, &pixels)?;
    let mut slot = None;
    let output = OffscreenTarget::ensure(&mut slot, &dx.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM)?;
    unsafe {
        dx.context.ClearRenderTargetView(&output.rtv, &[0.; 4]);
    }
    let ctx = make_ctx(&dx, &output.rtv, Some(&source), w, h, 0.);
    BackdropBlurSurface::new(0., BackdropBlurCache::default())
        .rounded_filter(15., 1.4)
        .paint_dx11(&ctx)?;
    let im = dx.readback_rgba(&output.texture)?;
    assert_eq!(im.get_pixel(1, 1).0, [0; 4]);
    assert_eq!(im.get_pixel(w - 2, h - 2).0, [0; 4]);
    let [r, g, b, a] = im.get_pixel(w / 2, h / 2).0;
    assert!(r > 140 && g < 80 && b < 40, "filtered: {r}, {g}, {b}");
    assert_eq!(a, 200);
    Ok(())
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
    #[cfg(windows)]
    assert!(ensure_media_foundation_started().is_ok());

    let sync = MvSyncController::default();
    assert_eq!(MvDisplayMode::Ambient.video_opacity(), 0.24);
    assert_eq!(
        MvDisplayMode::Lyrics.video_opacity(),
        MvDisplayMode::Ambient.video_opacity()
    );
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

#[cfg(windows)]
#[test]
fn liquid_glass_playbar_preserves_cover_colors_and_suppresses_small_print() -> anyhow::Result<()> {
    let dx = Dx11Context::new_headless()?;
    let (w, h) = (1180, 72);
    let mut storage = None;
    let dst = OffscreenTarget::ensure(
        &mut storage, &dx.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM,
    )?;
    let mut pixels = Vec::new();
    for _ in 0..h {
        for x in 0..w {
            pixels.extend_from_slice(&match x {
                0..=439 => [55, 203, 152, 255],
                440..=499 => [0, 0, 0, 255],
                500..=799 => [218, 94, 144, 255],
                800..=999 if x % 6 < 2 => [15, 15, 15, 255],
                1100..=1179 => [128, 128, 128, 255],
                _ => [245, 245, 245, 255],
            });
        }
    }
    let (_tex, srv) = create_rgba_texture(&dx.device, w, h, &pixels)?;
    let mut ctx = make_ctx(&dx, &dst.rtv, Some(&srv), w, h, 36.);
    ctx.backdrop_frame_id = 1;
    unsafe { dx.context.ClearRenderTargetView(&dst.rtv, &[0.; 4]) };
    let mut renderer = Dx11LiquidGlassRenderer::new(&dx.device)?;
    use LiquidGlassVariant::{Floating, PlayerBar};
    for (variant, tone, theme, blacks, whites) in [
        (Floating, MaterialTone::Dark, LiquidGlassTheme::DEFAULT_DARK, 20..=50, 105..=133),
        (Floating, MaterialTone::Light, LiquidGlassTheme::DEFAULT_LIGHT, 150..=177, 220..=255),
        (PlayerBar, MaterialTone::Dark, LiquidGlassTheme::DEFAULT_DARK, 20..=50, 105..=133),
        (PlayerBar, MaterialTone::Light, LiquidGlassTheme::DEFAULT_LIGHT, 133..=142, 225..=245),
    ] {
        renderer.composite_to_rtv(
            &dx.context, &dst.rtv, &srv, &ctx, tone, theme,
            LiquidGlassPointerState::default(), false, None, ctx.backdrop_frame_id,
            variant, LiquidGlassQuality::Performance,
        )?;
        let image = dx.readback_rgba(&dst.texture)?;
        let green = image.get_pixel(230, 36);
        let pink = image.get_pixel(650, 36);
        assert!(green[1].saturating_sub(green[0]) > 50);
        assert!(pink[0].saturating_sub(pink[1]) > 45);
        let black = image.get_pixel(470, 36)[0];
        let white = image.get_pixel(1080, 36)[0];
        assert!(blacks.contains(&black), "{variant:?} {tone:?} black: {black}");
        assert!(whites.contains(&white), "{variant:?} {tone:?} white: {white}");
        if tone == MaterialTone::Light {
            let gray = image.get_pixel(1130, 36)[0];
            assert!((145..=175).contains(&gray), "mid-gray through light glass: {gray}");
            assert!(green[1].saturating_sub(green[0]) > 85);
            assert!(pink[0].saturating_sub(pink[1]) > 75);
            if variant == PlayerBar {
                // Keep the dark gaps between album covers distinct from mid-gray.
                assert!(gray > black + 16, "gray: {gray}, black: {black}");
                assert!(white > black + 85);
            }
        }
        let strokes: Vec<_> = (850..950).map(|x| image.get_pixel(x, 36)[0]).collect();
        let residual = strokes.iter().max().unwrap() - strokes.iter().min().unwrap();
        assert!(residual < 9, "{variant:?} {tone:?} small print residual: {residual}");
        // The top edge stays flat all the way to the beginning of the corner arc.
        assert!(image.get_pixel(50, 1)[3] > 250);
        assert!(image.get_pixel(1, 1)[3] < 5);
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn liquid_glass_bevel_folds_a_sharp_boundary_without_blur_or_highlights() -> anyhow::Result<()> {
    let dx = Dx11Context::new_headless()?;
    let (w, h) = (320, 72);
    let mut storage = None;
    let dst = OffscreenTarget::ensure(
        &mut storage, &dx.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM,
    )?;
    let pixels = image::RgbaImage::from_fn(w, h, |_, y| {
        let value = if y < 23 { 0 } else { 255 };
        image::Rgba([value, value, value, 255])
    });
    let (_tex, srv) = create_rgba_texture(&dx.device, w, h, pixels.as_raw())?;
    let ctx = make_ctx(&dx, &dst.rtv, Some(&srv), w, h, 36.);
    let mut renderer = Dx11LiquidGlassRenderer::new(&dx.device)?;
    let mut render = |variant, tone, displacement_scale| -> anyhow::Result<_> {
        let base = match tone {
            MaterialTone::Dark => LiquidGlassTheme::DEFAULT_DARK,
            MaterialTone::Light => LiquidGlassTheme::DEFAULT_LIGHT,
        };
        let theme = LiquidGlassTheme {
            blur_amount: 0.,
            specular_opacity: 0.,
            displacement_scale,
            ..base
        };
        renderer.composite_to_rtv(
            &dx.context, &dst.rtv, &srv, &ctx, tone, theme,
            LiquidGlassPointerState::default(), false, None, ctx.backdrop_frame_id,
            variant, LiquidGlassQuality::Performance,
        )?;
        dx.readback_rgba(&dst.texture)
    };
    let flat = render(LiquidGlassVariant::Floating, MaterialTone::Dark, 0.)?;
    let lens = render(LiquidGlassVariant::Floating, MaterialTone::Dark, 100.)?;
    let x = w / 2;
    // White appears twice: as an inverted strip, then in its actual position.
    assert!(flat.get_pixel(x, 2)[1] < 40);
    let edge: Vec<_> = (0..12).map(|y| lens.get_pixel(x, y).0).collect();
    assert!(lens.get_pixel(x, 2)[1] > 160, "{edge:?}");
    assert!(lens.get_pixel(x, 10)[1] < 40);
    assert_eq!(lens.get_pixel(x, 36), flat.get_pixel(x, 36));
    assert!(lens.get_pixel(x, 36)[1] > 100);
    assert!((2..7).any(|y| {
        let p = lens.get_pixel(x, y);
        p[0].abs_diff(p[2]) > 45
    }));
    let flat = render(LiquidGlassVariant::PlayerBar, MaterialTone::Light, 0.)?;
    let lens = render(LiquidGlassVariant::PlayerBar, MaterialTone::Light, 100.)?;
    assert!(lens.get_pixel(x, 2)[1] > flat.get_pixel(x, 2)[1] + 120);
    // The reading area must preserve the one-pixel step with diffusion disabled.
    assert!(lens.get_pixel(x, 23)[1] > lens.get_pixel(x, 22)[1] + 90);
    assert_eq!(lens.get_pixel(x, 36), flat.get_pixel(x, 36));
    Ok(())
}

#[cfg(windows)]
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
    let mut ctx = make_ctx(&dx, &dummy.rtv, Some(&bg_srv), w, h, 22.0);
    // A non-zero generation exercises the shared blur cache used by consecutive glass surfaces.
    ctx.backdrop_frame_id = 1;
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

    glass_renderer
        .composite_to_rtv(
            &dx.context,
            &dummy.rtv,
            &bg_srv,
            &ctx,
            MaterialTone::Light,
            LiquidGlassTheme::DEFAULT_LIGHT,
            ptr,
            true,
            None,
            ctx.backdrop_frame_id,
            LiquidGlassVariant::Clear,
            LiquidGlassQuality::High,
        )
        .expect("clear/high liquid glass pass");
    let clear_img = dx.readback_rgba(&dummy.texture).expect("readback clear glass");
    assert_eq!(clear_img.get_pixel(w / 2, h / 2).0[3], 255);

    // Different blur keys in one frame must keep independent cached textures.
    // Re-rendering Regular after Clear should produce the same pixels as before
    // Clear; otherwise the shared ping-pong chain has overwritten its cache.
    let transparent = [0.0f32, 0.0, 0.0, 0.0];
    unsafe { dx.context.ClearRenderTargetView(&dummy.rtv, &transparent) };
    glass_renderer
        .composite_to_rtv(
            &dx.context,
            &dummy.rtv,
            &bg_srv,
            &ctx,
            MaterialTone::Light,
            LiquidGlassTheme::DEFAULT_LIGHT,
            ptr,
            true,
            None,
            ctx.backdrop_frame_id,
            LiquidGlassVariant::Regular,
            LiquidGlassQuality::Performance,
        )
        .expect("regular baseline liquid glass pass");
    let regular_before = dx.readback_rgba(&dummy.texture).expect("readback regular baseline");

    unsafe { dx.context.ClearRenderTargetView(&dummy.rtv, &transparent) };
    glass_renderer
        .composite_to_rtv(
            &dx.context,
            &dummy.rtv,
            &bg_srv,
            &ctx,
            MaterialTone::Light,
            LiquidGlassTheme::DEFAULT_LIGHT,
            ptr,
            true,
            None,
            ctx.backdrop_frame_id,
            LiquidGlassVariant::Clear,
            LiquidGlassQuality::High,
        )
        .expect("clear cache-isolation liquid glass pass");

    unsafe { dx.context.ClearRenderTargetView(&dummy.rtv, &transparent) };
    glass_renderer
        .composite_to_rtv(
            &dx.context,
            &dummy.rtv,
            &bg_srv,
            &ctx,
            MaterialTone::Light,
            LiquidGlassTheme::DEFAULT_LIGHT,
            ptr,
            true,
            None,
            ctx.backdrop_frame_id,
            LiquidGlassVariant::Regular,
            LiquidGlassQuality::Performance,
        )
        .expect("regular cache-isolation liquid glass pass");
    let regular_after = dx.readback_rgba(&dummy.texture).expect("readback regular after clear");
    assert_eq!(
        regular_before.as_raw(),
        regular_after.as_raw(),
        "Clear blur must not overwrite the cached Regular blur texture"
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
    // 2:1 film in a square viewport: cinema letterboxes, ambient center-crops.
    let square = make_ctx(&dx, &dummy.rtv, None, 64, 64, 0.);
    let film = MvDecodedPixels::Nv12(synthesize_test_nv12_frame(128, 64, 0));
    let square_pixels = |renderer: &mut Dx11MvRenderer, mode| {
        let texture = renderer
            .render_to_offscreen(&dx.context, &square, &film, mode)
            .unwrap();
        dx.readback_rgba(&texture).unwrap()
    };
    let cinema = square_pixels(&mut mv_renderer, MvDisplayMode::Cinema);
    for y in [0, 15, 48, 63] {
        assert_eq!(cinema.get_pixel(8, y).0, [0, 0, 0, 255]);
    }
    assert!(cinema.get_pixel(8, 16)[0] > 230);
    let ambient = square_pixels(&mut mv_renderer, MvDisplayMode::Ambient);
    let left = ambient.get_pixel(8, 0).0; // yellow, not the outer white band
    let right = ambient.get_pixel(56, 63).0; // red, not the outer blue band
    assert!(left[0] > 25 && left[1] > 25 && left[2] < 12, "{left:?}");
    assert!(right[0] > 35 && right[1] < 12 && right[2] < 12, "{right:?}");

    // 5. Polymorphic gpui::CustomGpuSurface Trait Integration
    // ------------------------------------------------------------------------
    let custom_fluid = FluidBackdropSurface::new(FluidBackdropState::default());
    assert!(!custom_fluid.needs_backdrop());
    custom_fluid
        .paint_dx11(&fluid_ctx)
        .expect("CustomGpuSurface fluid paint_dx11");

    let custom_glass = LiquidGlassSurface::new(LiquidGlassSurfaceParams::default());
    assert!(custom_glass.needs_backdrop());
    assert!(custom_glass.can_share_backdrop());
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

#[cfg(windows)]
#[test]
fn wallpaper_backdrop_applies_blur_dim_brightness_scale_and_position() {
    let dx = Dx11Context::new_headless().expect("DX11 headless");
    let mut dummy_rtv = None;
    let dummy = OffscreenTarget::ensure(
        &mut dummy_rtv,
        &dx.device,
        64,
        64,
        windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    )
    .expect("dummy target");
    let ctx = make_ctx(&dx, &dummy.rtv, None, 64, 64, 0.0);

    // 128x64 image: left half pure red, right half pure blue
    let mut img_rgba = vec![0u8; 128 * 64 * 4];
    for y in 0..64 {
        for x in 0..128 {
            let p = (y * 128 + x) * 4;
            if x < 64 {
                img_rgba[p] = 240;
                img_rgba[p + 1] = 20;
                img_rgba[p + 2] = 20;
            } else {
                img_rgba[p] = 20;
                img_rgba[p + 1] = 20;
                img_rgba[p + 2] = 240;
            }
            img_rgba[p + 3] = 255;
        }
    }
    let bmp = WallpaperImageBitmap {
        cache_key: "test-split".into(),
        width: 128,
        height: 64,
        rgba_pixels: Arc::from(img_rgba),
    };

    let mut renderer = Dx11WallpaperBackdropRenderer::new(&dx.device).expect("wallpaper renderer");

    // Left position -> samples red half
    let left_tex = renderer
        .render_to_offscreen(
            &dx.context,
            &ctx,
            &WallpaperBackdropParams {
                image: Some(bmp.clone()),
                position_x: 0.0,
                position_y: 0.5,
                scale: 1.0,
                ..Default::default()
            },
        )
        .expect("left render");
    let left_img = dx.readback_rgba(&left_tex).expect("readback left");
    let c_left = left_img.get_pixel(32, 32).0;
    assert!(c_left[0] > 200 && c_left[2] < 40, "expected red: {c_left:?}");

    // Right position -> samples blue half
    let right_tex = renderer
        .render_to_offscreen(
            &dx.context,
            &ctx,
            &WallpaperBackdropParams {
                image: Some(bmp.clone()),
                position_x: 1.0,
                position_y: 0.5,
                scale: 1.0,
                ..Default::default()
            },
        )
        .expect("right render");
    let right_img = dx.readback_rgba(&right_tex).expect("readback right");
    let c_right = right_img.get_pixel(32, 32).0;
    assert!(
        c_right[2] > 200 && c_right[0] < 40,
        "expected blue: {c_right:?}"
    );

    // Dim + brightness cuts luminance
    let dim_tex = renderer
        .render_to_offscreen(
            &dx.context,
            &ctx,
            &WallpaperBackdropParams {
                image: Some(bmp.clone()),
                position_x: 0.0,
                brightness: 0.5,
                dim: 0.5,
                ..Default::default()
            },
        )
        .expect("dim render");
    let dim_img = dx.readback_rgba(&dim_tex).expect("readback dim");
    let c_dim = dim_img.get_pixel(32, 32).0;
    assert!(
        c_dim[0] < 80 && c_dim[0] > 30,
        "expected dimmed red (~60): {c_dim:?}"
    );

    // Center position + blur softens boundary between red and blue
    let blur_tex = renderer
        .render_to_offscreen(
            &dx.context,
            &ctx,
            &WallpaperBackdropParams {
                image: Some(bmp),
                position_x: 0.5,
                blur_px: 12.0,
                ..Default::default()
            },
        )
        .expect("blur render");
    let blur_img = dx.readback_rgba(&blur_tex).expect("readback blur");
    let c_center = blur_img.get_pixel(32, 32).0;
    assert!(
        c_center[0] > 70 && c_center[2] > 70,
        "expected blurred purple boundary mix: {c_center:?}"
    );
}

#[cfg(windows)]
#[test]
fn liquid_glass_live_backdrop_sampling_drives_adaptive_tone() {
    let dx = Dx11Context::new_headless().expect("DX11 headless");
    let mut target = None;
    let dst = OffscreenTarget::ensure(
        &mut target,
        &dx.device,
        64,
        64,
        windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    )
    .expect("target");
    let white_bg = vec![245u8; 64 * 64 * 4];
    let (_bg_tex, bg_srv) = create_rgba_texture(&dx.device, 64, 64, &white_bg).expect("bg");

    let mut params = LiquidGlassSurfaceParams::default();
    params.app_tone = MaterialTone::Light;
    params.settings.adaptive_tone = true;
    params.settings.over_light = false;
    params.sampled_luminance = None;

    let surface = LiquidGlassSurface::new(params);
    assert!(surface.sampled_luminance().is_none());

    let ctx = make_ctx(&dx, &dst.rtv, Some(&bg_srv), 64, 64, 12.0);
    surface
        .paint_dx11(&ctx)
        .expect("LiquidGlassSurface paint_dx11 with live backdrop sampling");
    assert!(surface.sampled_luminance().is_none());
    assert!(surface.needs_follow_up_frame());

    // Synchronize the test device only. Production polls without blocking.
    dx.readback_rgba(&dst.texture).expect("finish submitted GPU work");
    surface.paint_dx11(&ctx).expect("collect backdrop sample");
    assert!(!surface.needs_follow_up_frame());
    let luma = surface
        .sampled_luminance()
        .expect("DX11 adaptive_tone should sample backdrop luminance");
    assert!(
        luma > ADAPTIVE_TONE_LUMINANCE_THRESHOLD,
        "expected bright white backdrop luminance > 0.62, got {luma}"
    );
}

#[cfg(windows)]
#[test]
fn wallpaper_presentation_applies_object_fit_scrim_perspective_and_quality_on_dx11()->anyhow::Result<()>{
 use twilight_gpu_fx::mv_video::{WallpaperPresentation as P,WallpaperFit as Fit};
 let dx=Dx11Context::new_headless()?;let mut storage=None;
 let target=OffscreenTarget::ensure(&mut storage,&dx.device,200,180,DXGI_FORMAT_B8G8R8A8_UNORM)?;
 let ctx=make_ctx(&dx,&target.rtv,None,200,180,0.);
 let surface=MvVideoSurface::new(MvDisplayMode::Wallpaper);
 let paint=|layout:P|->anyhow::Result<Vec<u8>>{surface.set_wallpaper_layout(layout);surface.paint_dx11(&ctx)?;Ok(dx.readback_rgba(&target.texture)?.into_raw())};
 let picture=|w:u32,h:u32,bytes:Vec<u8>|MvDecodedPixels::Rgba(gpui::SurfaceRgbaFrame{width:w,height:h,pixels:bytes.into(),is_bgra:false,opacity:1.,uv_origin:[0.,0.],uv_size:[1.,1.]});
 let mut bars=vec![];for _ in 0..10{for x in 0..40{bars.extend_from_slice(if x<10||x>=30{&[250,0,0,255]}else{&[0,240,0,255]});}}
 surface.set_picture(Some(picture(40,10,bars)));
 let pixel=|image:&[u8],x:usize,y:usize|<[u8;4]>::try_from(&image[(200*y+x)*4..(200*y+x+1)*4]).unwrap();
 let base=P{darkening:0.,..Default::default()};
 let cover=paint(base)?;assert!(pixel(&cover,2,90)[1]>200);
 let fill=paint(P{fit:Fit::Fill,..base})?;assert!(pixel(&fill,2,90)[0]>220);
 let contain=paint(P{fit:Fit::Contain,darkening:0.5,..base})?;assert!(pixel(&contain,100,3)[..3].iter().all(|c|*c<3));assert!((114..=125).contains(&pixel(&contain,100,90)[1]));
 let moved=paint(P{fit:Fit::Contain,x:0.4,y:0.4,z:150.,zoom:0.5,..base})?;assert!(pixel(&moved,100,90)[..3].iter().all(|c|*c<3));
 // A comb above the 720p raster frequency distinguishes actual sampling from a settings-only switch.
 let mut comb=Vec::with_capacity(36*1440*4);
 for y in 0..1440{for _ in 0..36{let c=if y%2==0{0}else{240};comb.extend([c,c,c,255]);}}
 surface.set_picture(Some(picture(36,1440,comb)));
 let native=paint(P{fit:Fit::Fill,..base})?;let low=paint(P{fit:Fit::Fill,raster_height:720,..base})?;
 let mean=|v:&[u8]|(0..180).map(|y|pixel(v,100,y)[0] as i32).collect::<Vec<_>>();
 // The actual presentations can coincide at an exactly 8:1 viewport. Shift the
 // element by a fractional device pixel to reveal the original signal's phase.
 let shifted=paint(P{fit:Fit::Fill,y:0.001,..base})?;let shifted_low=paint(P{fit:Fit::Fill,y:0.001,raster_height:720,..base})?;
 assert!(mean(&low).iter().all(|v|(110..=130).contains(v)));assert!(mean(&shifted).iter().zip(mean(&shifted_low)).filter(|(a,b)|(**a-*b).abs()>20).count()>140);assert_eq!(native.len(),low.len());Ok(())
}
