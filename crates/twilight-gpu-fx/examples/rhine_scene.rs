//! Controlled hardware DX11 captures; does not open a window or touch playback.
use anyhow::{Context, Result};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use twilight_gpu_fx::{Dx11Context, rhine::*};

fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    anyhow::ensure!(
        args.len() >= 2,
        "rhine_scene <installed-package-root> <new-output-directory> [cover-png-directory]"
    );
    let package = PathBuf::from(&args[0]);
    let out = PathBuf::from(&args[1]);
    anyhow::ensure!(!out.exists(), "capture directory already exists");
    std::fs::create_dir_all(&out)?;
    let asset = Arc::new(CaseAsset::load(&package)?);
    let gpu = Dx11Context::new_headless()?;
    anyhow::ensure!(
        !gpu.is_warp,
        "hardware GPU unavailable; WARP does not satisfy real GPU acceptance"
    );
    let mut renderer = Dx11ArchiveRenderer::new(&gpu.device, asset.clone())?;
    let mut covers = HashMap::new();
    for i in 0..12 {
        if let Some(dir) = args.get(2) {
            let path = PathBuf::from(dir).join(format!("cover-{i}.png"));
            let pixels = image::open(&path)
                .with_context(|| format!("cover {}", path.display()))?
                .to_rgba8();
            covers.insert(
                format!("album-{i}"),
                CoverBitmap {
                    revision: 1,
                    pixels: Arc::new(pixels),
                },
            );
        }
    }
    let mut scene = ArchiveScene::default();
    scene.reduced_motion = true;
    scene.covers = Arc::new(covers);
    scene.columns = (0..4)
        .map(|lane| ArchiveColumn {
            id: format!("genre-{lane}"),
            name: ["Ambient", "Electronic", "Chamber", "Jazz"][lane].into(),
            albums: (lane * 3..lane * 3 + 3)
                .map(|i| format!("album-{i}"))
                .collect(),
        })
        .collect();
    for (name, tone, detail, lyrics, overview, w, h) in [
        (
            "shelf-day",
            ArchiveTone::Day,
            false,
            false,
            false,
            1440,
            900,
        ),
        (
            "detail-day",
            ArchiveTone::Day,
            true,
            false,
            false,
            1440,
            900,
        ),
        ("lyrics-day", ArchiveTone::Day, true, true, false, 1440, 900),
        (
            "overview-day",
            ArchiveTone::Day,
            false,
            false,
            true,
            1440,
            900,
        ),
        (
            "shelf-night",
            ArchiveTone::Night,
            false,
            false,
            false,
            1440,
            900,
        ),
        (
            "detail-night",
            ArchiveTone::Night,
            true,
            false,
            false,
            1440,
            900,
        ),
        (
            "lyrics-night-portrait",
            ArchiveTone::Night,
            true,
            true,
            false,
            390,
            844,
        ),
    ] {
        scene.tone = tone;
        scene.detail = detail;
        scene.lyrics = lyrics;
        scene.overview = overview;
        let frame = scene.frame(w as f32, h as f32, 1. / 60.);
        renderer
            .render_image(&gpu.context, &frame, w, h)?
            .save(out.join(format!("{name}.png")))?;
        println!(
            "{name}: cells={} camera={:?}",
            frame.visible_cells(),
            frame.camera
        );
    }
    println!(
        "hardware=true meshes={} vertices={} triangles={}",
        asset.materials.len(),
        asset.vertex_count,
        asset.triangle_count
    );
    Ok(())
}
