//! Compiles HLSL shaders under `shaders/` via Windows SDK `fxc.exe` at build time
//! so Shader Model 4.1 syntax is verified statically and precompiled DXBC bytes
//! are embedded directly in the binary.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{self, Command},
};

struct ShaderEntry {
    file: &'static str,
    entry: &'static str,
    target: &'static str,
    const_name: &'static str,
}

const SHADERS: &[ShaderEntry] = &[
    ShaderEntry { file:"shaders/welcome_sky.hlsl", entry:"welcome_sky_ps", target:"ps_4_1", const_name:"WELCOME_SKY_PS" },
    ShaderEntry { file: "shaders/cover_drift.hlsl", entry: "cover_drift_scene_ps", target: "ps_4_1", const_name: "COVER_DRIFT_SCENE_PS" },
    ShaderEntry { file: "shaders/cover_drift.hlsl", entry: "cover_drift_present_ps", target: "ps_4_1", const_name: "COVER_DRIFT_PRESENT_PS" },
    ShaderEntry { file: "shaders/cover_mipmap.hlsl", entry: "cover_mipmap_vs", target: "vs_4_1", const_name: "COVER_MIPMAP_VS" },
    ShaderEntry { file: "shaders/cover_mipmap.hlsl", entry: "cover_mipmap_ps", target: "ps_4_1", const_name: "COVER_MIPMAP_PS" },
    ShaderEntry { file: "shaders/lyric_viewport_mask.hlsl", entry: "lyric_viewport_mask_ps", target: "ps_4_1", const_name: "LYRIC_VIEWPORT_MASK_PS" },
    ShaderEntry { file: "shaders/lettering_ink.hlsl", entry: "lettering_ink_ps", target: "ps_4_1", const_name: "LETTERING_INK_PS" },
    ShaderEntry { file: "shaders/appearance_preview.hlsl", entry: "appearance_preview_ps", target: "ps_4_1", const_name: "APPEARANCE_PREVIEW_PS" },
    ShaderEntry { file: "shaders/rhine.hlsl", entry: "rhine_mesh_vs", target: "vs_4_1", const_name: "RHINE_MESH_VS" },
    ShaderEntry { file: "shaders/rhine.hlsl", entry: "rhine_mesh_ps", target: "ps_4_1", const_name: "RHINE_MESH_PS" },
    ShaderEntry { file: "shaders/rhine.hlsl", entry: "rhine_shadow_vs", target: "vs_4_1", const_name: "RHINE_SHADOW_VS" },
    ShaderEntry { file: "shaders/rhine.hlsl", entry: "rhine_shadow_ps", target: "ps_4_1", const_name: "RHINE_SHADOW_PS" },
    ShaderEntry { file: "shaders/rhine.hlsl", entry: "rhine_quad_vs", target: "vs_4_1", const_name: "RHINE_QUAD_VS" },
    ShaderEntry { file: "shaders/rhine.hlsl", entry: "rhine_present_ps", target: "ps_4_1", const_name: "RHINE_PRESENT_PS" },
    ShaderEntry { file: "shaders/rhine.hlsl", entry: "rhine_copy_ps", target: "ps_4_1", const_name: "RHINE_COPY_PS" },
    ShaderEntry { file: "shaders/rhine.hlsl", entry: "rhine_cover_ps", target: "ps_4_1", const_name: "RHINE_COVER_PS" },
    ShaderEntry { file: "shaders/rhine.hlsl", entry: "rhine_ao_ps", target: "ps_4_1", const_name: "RHINE_AO_PS" },
    ShaderEntry { file: "shaders/rhine_smaa.hlsl", entry: "rhine_smaa_edges_ps", target: "ps_4_1", const_name: "RHINE_SMAA_EDGES_PS" },
    ShaderEntry { file: "shaders/rhine_smaa.hlsl", entry: "rhine_smaa_weights_ps", target: "ps_4_1", const_name: "RHINE_SMAA_WEIGHTS_PS" },
    ShaderEntry { file: "shaders/rhine_smaa.hlsl", entry: "rhine_smaa_blend_ps", target: "ps_4_1", const_name: "RHINE_SMAA_BLEND_PS" },
    ShaderEntry {
        file: "shaders/stage_handoff.hlsl",
        entry: "stage_handoff_ps",
        target: "ps_4_1",
        const_name: "STAGE_HANDOFF_PS",
    },
    ShaderEntry {
        file: "shaders/ambient.hlsl",
        entry: "ambient_vs",
        target: "vs_4_1",
        const_name: "AMBIENT_VS",
    },
    ShaderEntry {
        file: "shaders/ambient.hlsl",
        entry: "ambient_ps",
        target: "ps_4_1",
        const_name: "AMBIENT_PS",
    },
    ShaderEntry {
        file: "shaders/liquid_glass.hlsl",
        entry: "fullscreen_quad_vs",
        target: "vs_4_1",
        const_name: "LIQUID_GLASS_FULLSCREEN_VS",
    },
    ShaderEntry {
        file: "shaders/liquid_glass.hlsl",
        entry: "liquid_glass_composite_vs",
        target: "vs_4_1",
        const_name: "LIQUID_GLASS_COMPOSITE_VS",
    },
    ShaderEntry {
        file: "shaders/liquid_glass.hlsl",
        entry: "kawase_down_ps",
        target: "ps_4_1",
        const_name: "LIQUID_GLASS_KAWASE_DOWN_PS",
    },
    ShaderEntry {
        file: "shaders/liquid_glass.hlsl",
        entry: "kawase_up_ps",
        target: "ps_4_1",
        const_name: "LIQUID_GLASS_KAWASE_UP_PS",
    },
    ShaderEntry {
        file: "shaders/liquid_glass.hlsl",
        entry: "liquid_glass_composite_ps",
        target: "ps_4_1",
        const_name: "LIQUID_GLASS_COMPOSITE_PS",
    },
    ShaderEntry {
        file: "shaders/liquid_glass.hlsl",
        entry: "liquid_glass_backdrop_sample_ps",
        target: "ps_4_1",
        const_name: "LIQUID_GLASS_BACKDROP_SAMPLE_PS",
    },
    ShaderEntry {
        file: "shaders/wallpaper_backdrop.hlsl",
        entry: "wallpaper_quad_vs",
        target: "vs_4_1",
        const_name: "WALLPAPER_QUAD_VS",
    },
    ShaderEntry {
        file: "shaders/wallpaper_backdrop.hlsl",
        entry: "wallpaper_backdrop_ps",
        target: "ps_4_1",
        const_name: "WALLPAPER_BACKDROP_PS",
    },
    ShaderEntry {
        file: "shaders/fluid_backdrop.hlsl",
        entry: "fluid_fbo_vs",
        target: "vs_4_1",
        const_name: "FLUID_FBO_VS",
    },
    ShaderEntry {
        file: "shaders/fluid_backdrop.hlsl",
        entry: "fluid_present_vs",
        target: "vs_4_1",
        const_name: "FLUID_PRESENT_VS",
    },
    ShaderEntry {
        file: "shaders/fluid_backdrop.hlsl",
        entry: "fluid_scene_ps",
        target: "ps_4_1",
        const_name: "FLUID_SCENE_PS",
    },
    ShaderEntry {
        file: "shaders/fluid_backdrop.hlsl",
        entry: "fluid_blur_ps",
        target: "ps_4_1",
        const_name: "FLUID_BLUR_PS",
    },
    ShaderEntry {
        file: "shaders/fluid_backdrop.hlsl",
        entry: "fluid_present_ps",
        target: "ps_4_1",
        const_name: "FLUID_PRESENT_PS",
    },
    ShaderEntry {
        file: "shaders/lyric_fx.hlsl",
        entry: "lyric_fullscreen_vs",
        target: "vs_4_1",
        const_name: "LYRIC_FULLSCREEN_VS",
    },
    ShaderEntry {
        file: "shaders/lyric_fx.hlsl",
        entry: "lyric_karaoke_vs",
        target: "vs_4_1",
        const_name: "LYRIC_KARAOKE_VS",
    },
    ShaderEntry {
        file: "shaders/lyric_fx.hlsl",
        entry: "lyric_blur_ps",
        target: "ps_4_1",
        const_name: "LYRIC_BLUR_PS",
    },
    ShaderEntry {
        file: "shaders/lyric_fx.hlsl",
        entry: "backdrop_blur_ps",
        target: "ps_4_1",
        const_name: "BACKDROP_BLUR_PS",
    },
    ShaderEntry {
        file: "shaders/lyric_fx.hlsl",
        entry: "backdrop_filter_ps",
        target: "ps_4_1",
        const_name: "BACKDROP_FILTER_PS",
    },
    ShaderEntry {
        file: "shaders/lyric_fx.hlsl",
        entry: "lyric_karaoke_ps",
        target: "ps_4_1",
        const_name: "LYRIC_KARAOKE_PS",
    },
    ShaderEntry {
        file: "shaders/mv_video.hlsl",
        entry: "mv_quad_vs",
        target: "vs_4_1",
        const_name: "MV_QUAD_VS",
    },
    ShaderEntry {
        file: "shaders/mv_video.hlsl",
        entry: "mv_present_ps",
        target: "ps_4_1",
        const_name: "MV_PRESENT_PS",
    },
];

fn main() {
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
    if matches!(target.as_str(), "linux" | "macos") {
        println!("cargo:rerun-if-changed=src/mv_video/decoder.c");
        let mut build = cc::Build::new();
        for name in ["libavformat", "libavcodec", "libavutil", "libswscale"] {
            let pkg = pkg_config::probe_library(name)
                .unwrap_or_else(|e| panic!("FFmpeg development package {name} required: {e}"));
            build.includes(pkg.include_paths);
        }
        build.file("src/mv_video/decoder.c").compile("twilight_movie");
        return;
    }
    if target != "windows" {
        return;
    }
    println!("cargo:rerun-if-changed=build.rs");
    for shader in SHADERS {
        println!("cargo:rerun-if-changed={}", shader.file);
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let binding_path = out_dir.join("fx_shaders_bytes.rs");
    if binding_path.exists() {
        fs::remove_file(&binding_path).expect("remove stale shader binding file");
    }

    let fxc = find_fxc_compiler();
    let mut binding_file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&binding_path)
        .expect("create fx_shaders_bytes.rs");

    for shader in SHADERS {
        let source_path = manifest_dir.join(shader.file);
        let dxbc_path = out_dir.join(format!("{}.dxbc", shader.entry));

        let output = Command::new(&fxc)
            .args([
                "/T",
                shader.target,
                "/E",
                shader.entry,
                "/WX",
                "/O3",
                "/Fo",
                dxbc_path.to_str().unwrap(),
                source_path.to_str().unwrap(),
            ])
            .output()
            .unwrap_or_else(|err| panic!("failed to invoke fxc.exe for {}: {err}", shader.entry));

        if !output.status.success() {
            println!(
                "cargo::error=HLSL compilation failed for {} ({}):\n{}",
                shader.entry,
                shader.target,
                String::from_utf8_lossy(&output.stderr)
            );
            process::exit(1);
        }

        writeln!(
            binding_file,
            "pub(crate) const {}: &[u8] = include_bytes!(r#\"{}\"#);",
            shader.const_name,
            dxbc_path.display()
        )
        .expect("write shader const");
    }
}

fn find_fxc_compiler() -> String {
    if let Ok(path) = std::env::var("GPUI_FXC_PATH")
        && Path::new(&path).exists()
    {
        return path;
    }

    if let Ok(output) = Command::new("where.exe").arg("fxc.exe").output()
        && output.status.success()
    {
        let first = String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if !first.is_empty() && Path::new(&first).exists() {
            return first;
        }
    }

    #[cfg(windows)]
    if let Ok(Some(path)) = find_latest_windows_sdk_binary("fxc.exe")
        && path.exists()
    {
        return path.to_string_lossy().into_owned();
    }

    panic!("Failed to locate fxc.exe; ensure Windows SDK bin path or GPUI_FXC_PATH is set");
}

#[cfg(windows)]
fn find_latest_windows_sdk_binary(
    binary: &str,
) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    let key = windows_registry::LOCAL_MACHINE
        .open("SOFTWARE\\WOW6432Node\\Microsoft\\Microsoft SDKs\\Windows\\v10.0")?;
    let install_folder: String = key.get_string("InstallationFolder")?;
    let bin_root = Path::new(&install_folder).join("bin");
    let mut versions: Vec<String> = fs::read_dir(&bin_root)?
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    versions.sort_by_key(|s| {
        s.split('.')
            .filter_map(|part| part.parse::<u32>().ok())
            .collect::<Vec<_>>()
    });
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => return Err(format!("Unsupported architecture: {other}").into()),
    };
    Ok(versions
        .last()
        .map(|ver| bin_root.join(ver).join(arch).join(binary)))
}
