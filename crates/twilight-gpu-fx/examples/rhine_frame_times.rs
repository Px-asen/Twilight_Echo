//! Hardware-only, fixed-step archive replay. Usage: rhine_frame_times <package> <new-output-dir> [frames per phase].
//! Wait for one pixel at the end of each frame, not a full screenshot or just CPU submission.
use anyhow::{Context, Result, ensure};
use gpui::{Bounds, ContentMask, CustomGpuSurface, Dx11SurfaceContext, ScaledPixels, Size};
use std::{path::PathBuf, sync::Arc, time::Instant};
use twilight_gpu_fx::{Dx11Context, dx11::OffscreenTarget, rhine::*};
use windows::Win32::Graphics::{Direct3D11::*, Dxgi::Common::*};
use windows_core::Interface;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let root = PathBuf::from(args.next().context("installed package root")?);
    let out = PathBuf::from(args.next().context("new capture directory")?);
    let count: usize = args.next().map(|n| n.parse()).transpose()?.unwrap_or(300);
    ensure!(count >= 100);
    std::fs::create_dir(&out)?;
    let asset = Arc::new(CaseAsset::load(&root)?);
    let gpu = Dx11Context::new_headless()?;
    ensure!(!gpu.is_warp, "hardware GPU required");
    let (w, h) = (1440, 900);
    let mut target = None;
    let target =
        OffscreenTarget::ensure(&mut target, &gpu.device, w, h, DXGI_FORMAT_R8G8B8A8_UNORM)?;
    let bounds = Bounds {
        origin: Default::default(),
        size: Size::new(ScaledPixels(w as f32), ScaledPixels(h as f32)),
    };
    let ctx = Dx11SurfaceContext {
        device: gpu.device.as_raw(),
        device_context: gpu.context.as_raw(),
        render_target_view: target.rtv.as_raw(),
        depth_stencil_view: std::ptr::null_mut(),
        backdrop_srv: std::ptr::null_mut(),
        backdrop_texture: std::ptr::null_mut(),
        backdrop_frame_id: 0,
        viewport_width: w,
        viewport_height: h,
        bounds,
        content_mask: ContentMask { bounds },
        corner_radii: Default::default(),
        depth: 0.5,
    };
    let mut pixel = None;
    // SAFETY: Single-sample staging texture matches the offscreen color format.
    unsafe {
        gpu.device.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Width: 1,
                Height: 1,
                MipLevels: 1,
                ArraySize: 1,
                Format: target.format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            },
            None,
            Some(&mut pixel),
        )?;
    }
    let pixel = pixel.context("staging pixel")?;
    let cache = ArchiveGpuCache::default();
    let mut scene = ArchiveScene::default();
    scene.lighting = Lighting::default();
    let covers = ["square", "portrait", "landscape"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            Ok(CoverBitmap::load(
                &root.join(format!("dist/demo-covers/{name}.png")),
                i as u64 + 1,
            )?
            .thumbnail(256))
        })
        .collect::<Result<Vec<_>>>()?;
    scene.columns = (0..4)
        .map(|lane| ArchiveColumn {
            id: lane.to_string(),
            name: format!("Genre {lane}"),
            albums: (0..60).map(|row| format!("album-{lane}-{row}")).collect(),
        })
        .collect();
    for (i, id) in scene.columns.iter().flat_map(|c| &c.albums).enumerate() {
        let mut cover = covers[i % covers.len()].clone();
        cover.pixels = Arc::new((*cover.pixels).clone());
        Arc::make_mut(&mut scene.covers).insert(id.clone(), cover);
    }
    let mut csv = String::from("phase,frame,submit_ms,complete_ms\n");
    for phase in ["shelf", "browse", "lyrics"] {
        scene.detail = phase == "lyrics";
        scene.lyrics = scene.detail;
        let warmup = if scene.detail { 240 } else { 24 };
        let mut times = Vec::with_capacity(count);
        for n in 0..warmup + count {
            let start = Instant::now();
            if n >= warmup && phase == "browse" && (n - warmup) % 12 == 0 {
                scene.navigate(0, 1);
            }
            let frame = scene.frame(w as f32, h as f32, 1. / 60.);
            ArchiveSurface {
                asset: asset.clone(),
                cache: cache.clone(),
                frame,
            }
            .paint_dx11(&ctx)?;
            let submit = start.elapsed().as_secs_f64() * 1000.;
            // SAFETY: The source box fits both textures. Blocking Map fences this frame's draws.
            unsafe {
                let area = D3D11_BOX {
                    right: 1,
                    bottom: 1,
                    back: 1,
                    ..Default::default()
                };
                gpu.context.CopySubresourceRegion(
                    &pixel,
                    0,
                    0,
                    0,
                    0,
                    &target.texture,
                    0,
                    Some(&area),
                );
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                gpu.context
                    .Map(&pixel, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                gpu.context.Unmap(&pixel, 0);
            }
            let ms = start.elapsed().as_secs_f64() * 1000.;
            if n >= warmup {
                times.push(ms);
                csv.push_str(&format!("{phase},{},{submit:.6},{ms:.6}\n", n - warmup));
            }
        }
        times.sort_by(f64::total_cmp);
        let slow = count.div_ceil(100);
        let fps = |s: &[f64]| 1000. * s.len() as f64 / s.iter().sum::<f64>();
        println!(
            "{phase}: {count} frames, {:.2} fps, 1% low {:.2}, p99 {:.2} ms, max {:.2} ms",
            fps(&times),
            fps(&times[count - slow..]),
            times[count - slow - 1],
            times[count - 1]
        );
        gpu.readback_rgba(&target.texture)?
            .save(out.join(format!("{phase}.png")))?;
    }
    std::fs::write(out.join("frames.csv"), csv)?;
    Ok(())
}
