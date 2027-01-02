//! An opacity group scales the finished pixels once, including alpha and nested groups.
use gpui::{
    Bounds, ContentMask, Corners, CustomGpuSurface, Dx11SurfaceContext, ScaledPixels, point, size,
};
use twilight_gpu_fx::{
    dx11::{self, Dx11Context, OffscreenTarget},
    lyric_viewport_mask::GroupOpacitySurface,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
use windows::core::Interface;

#[test]
fn nested_groups_mix_composited_pixels_and_replay_without_stale_backdrops() {
    let gpu = Dx11Context::new_headless().unwrap();
    let base = [26, 42, 80, 31u8];
    let panel = [165, 88, 30, 215u8];
    let top = [12, 203, 134, 138u8];
    let frame = |c: [u8; 4]| dx11::create_rgba_texture(&gpu.device, 8, 8, &c.repeat(64)).unwrap();
    let (background, bg_srv) = frame(base);
    let (mid, mid_srv) = frame(panel);
    let (ink, ink_srv) = frame(top);
    let mut outer_buffer = None;
    let mut inner_buffer = None;
    let outer = OffscreenTarget::ensure(
        &mut outer_buffer,
        &gpu.device,
        8,
        8,
        DXGI_FORMAT_R8G8B8A8_UNORM,
    )
    .unwrap();
    let inner = OffscreenTarget::ensure(
        &mut inner_buffer,
        &gpu.device,
        8,
        8,
        DXGI_FORMAT_R8G8B8A8_UNORM,
    )
    .unwrap();
    let bounds = Bounds::new(
        point(ScaledPixels(0.), ScaledPixels(0.)),
        size(ScaledPixels(8.), ScaledPixels(8.)),
    );
    let mut ctx = Dx11SurfaceContext {
        device: gpu.device.as_raw(),
        device_context: gpu.context.as_raw(),
        render_target_view: inner.rtv.as_raw(),
        depth_stencil_view: std::ptr::null_mut(),
        backdrop_texture: background.as_raw(),
        backdrop_srv: bg_srv.as_raw(),
        backdrop_frame_id: 0,
        viewport_width: 8,
        viewport_height: 8,
        bounds,
        content_mask: ContentMask { bounds },
        corner_radii: Corners::default(),
        depth: 0.,
    };
    let [open1, close1] = GroupOpacitySurface::pair(0.65);
    let [open2, close2] = GroupOpacitySurface::pair(0.4);
    for _ in 0..2 {
        ctx.backdrop_texture = background.as_raw();
        ctx.backdrop_srv = bg_srv.as_raw();
        ctx.render_target_view = outer.rtv.as_raw();
        open1.paint_dx11(&ctx).unwrap();
        ctx.backdrop_texture = mid.as_raw();
        ctx.backdrop_srv = mid_srv.as_raw();
        open2.paint_dx11(&ctx).unwrap();
        ctx.backdrop_texture = ink.as_raw();
        ctx.backdrop_srv = ink_srv.as_raw();
        ctx.render_target_view = inner.rtv.as_raw();
        close2.paint_dx11(&ctx).unwrap();
        ctx.backdrop_texture = inner.texture.as_raw();
        ctx.backdrop_srv = inner.srv.as_raw();
        ctx.render_target_view = outer.rtv.as_raw();
        close1.paint_dx11(&ctx).unwrap();
        let got = gpu.readback_rgba(&outer.texture).unwrap().get_pixel(4, 4).0;
        for i in 0..4 {
            let middle = (panel[i] as f32 * 0.6 + top[i] as f32 * 0.4).round();
            let expected = (base[i] as f32 * 0.35 + middle * 0.65).round();
            assert!(
                (got[i] as f32 - expected).abs() <= 1.,
                "{got:?} channel {i} expected {expected}"
            );
        }
    }
}
