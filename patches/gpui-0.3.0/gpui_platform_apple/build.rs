#![allow(clippy::disallowed_methods, reason = "build scripts are exempt")]

fn main() {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    apple_build::run();
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple_build {
    #[cfg(not(feature = "runtime_shaders"))]
    use std::ffi::OsString;
    use std::{
        env,
        path::{Path, PathBuf},
    };

    use cbindgen::Config;

    pub fn run() {
        let header_path = generate_shader_bindings();

        #[cfg(feature = "runtime_shaders")]
        emit_stitched_shaders(&header_path);
        #[cfg(not(feature = "runtime_shaders"))]
        compile_metal_shaders(&header_path);
    }

    fn generate_shader_bindings() -> PathBuf {
        let output_path = PathBuf::from(env::var("OUT_DIR").unwrap()).join("scene.h");

        let gpui_dir = find_gpui_crate_dir();

        let mut config = Config {
            include_guard: Some("SCENE_H".into()),
            language: cbindgen::Language::C,
            no_includes: true,
            ..Default::default()
        };
        config.export.include.extend([
            "Bounds".into(),
            "Corners".into(),
            "Edges".into(),
            "Size".into(),
            "Pixels".into(),
            "Hsla".into(),
            "ContentMask".into(),
            "Uniforms".into(),
            "AtlasTile".into(),
            "GlobalInputIndex".into(),
            "PathTileInputIndex".into(),
            "PathTile".into(),
            "PathCurve".into(),
            "PathPaint".into(),
            "ShadowInputIndex".into(),
            "Shadow".into(),
            "QuadInputIndex".into(),
            "Underline".into(),
            "UnderlineInputIndex".into(),
            "Quad".into(),
            "BorderStyle".into(),
            "SpriteInputIndex".into(),
            "MonochromeSprite".into(),
            "PolychromeSprite".into(),
            "SurfaceInputIndex".into(),
            "SurfaceBounds".into(),
            "TransformationMatrix".into(),
        ]);
        config.no_includes = true;
        config.enumeration.prefix_with_name = true;

        let mut builder = cbindgen::Builder::new();

        let crate_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());

        // Source files from gpui that define types used in shaders
        let gpui_src_paths = [
            gpui_dir.join("src/scene.rs"),
            gpui_dir.join("src/geometry.rs"),
            gpui_dir.join("src/color.rs"),
            gpui_dir.join("src/window.rs"),
            gpui_dir.join("src/platform.rs"),
        ];

        // Source files from this crate
        let local_src_paths = [crate_dir.join("src/metal_renderer.rs")];

        for src_path in gpui_src_paths.iter().chain(local_src_paths.iter()) {
            println!("cargo:rerun-if-changed={}", src_path.display());
            builder = builder.with_src(src_path);
        }

        builder
            .with_config(config)
            .generate()
            .expect("Unable to generate bindings")
            .write_to_file(&output_path);

        output_path
    }

    /// Locate the gpui crate directory relative to this crate. Resolved at
    /// build-script runtime against this crate's manifest dir, so no checkout
    /// path is baked into a compiled artifact (which corgi rejects).
    fn find_gpui_crate_dir() -> PathBuf {
        let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
        let sibling = manifest_dir.join("../gpui");
        if sibling.join("src/gpui.rs").is_file() {
            return sibling;
        }

        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = std::process::Command::new(cargo)
            .args(["metadata", "--format-version", "1"])
            .current_dir(&manifest_dir)
            .output()
            .expect("failed to run cargo metadata to locate gpui");
        assert!(
            output.status.success(),
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let metadata: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("failed to parse cargo metadata");
        let manifest_path = metadata["packages"]
            .as_array()
            .expect("missing packages in cargo metadata")
            .iter()
            .find(|package| package["name"].as_str() == Some("gpui"))
            .and_then(|package| package["manifest_path"].as_str())
            .expect("failed to find gpui package in cargo metadata");
        Path::new(manifest_path)
            .parent()
            .expect("gpui manifest_path has no parent directory")
            .to_path_buf()
    }

    /// To enable runtime compilation, we need to "stitch" the shaders file with the generated header
    /// so that it is self-contained.
    #[cfg(feature = "runtime_shaders")]
    fn emit_stitched_shaders(header_path: &Path) {
        fn stitch_header(header: &Path, shader_path: &Path) -> std::io::Result<PathBuf> {
            let header_contents = std::fs::read_to_string(header)?;
            let shader_contents = std::fs::read_to_string(shader_path)?;
            let stitched_contents = format!("{header_contents}\n{shader_contents}");
            let out_path =
                PathBuf::from(env::var("OUT_DIR").unwrap()).join("stitched_shaders.metal");
            std::fs::write(&out_path, stitched_contents)?;
            Ok(out_path)
        }
        let shader_source_path = "./src/shaders.metal";
        let shader_path = PathBuf::from(shader_source_path);
        stitch_header(header_path, &shader_path).unwrap();
        println!("cargo:rerun-if-changed={shader_source_path}");
    }

    #[cfg(not(feature = "runtime_shaders"))]
    fn compile_metal_shaders(header_path: &Path) {
        use std::process::{self, Command};

        println!("cargo:rerun-if-env-changed=SDKROOT");
        println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");

        // Build scripts run on the host, so the target platform must come from
        // Cargo's environment rather than `cfg!`. The target environment, not the
        // target name, identifies simulators: `x86_64-apple-ios` has no `-sim` suffix.
        let target_os = env::var("CARGO_CFG_TARGET_OS")
            .expect("Cargo sets CARGO_CFG_TARGET_OS for build scripts");
        let target_env = env::var("CARGO_CFG_TARGET_ENV")
            .expect("Cargo sets CARGO_CFG_TARGET_ENV for build scripts");
        let (sdk, minimum_version_argument) = match (target_os.as_str(), target_env.as_str()) {
            ("macos", _) => ("macosx", "-mmacosx-version-min=12.0"),
            ("ios", "sim") => ("iphonesimulator", "-mios-simulator-version-min=15.0"),
            ("ios", "") => ("iphoneos", "-mios-version-min=15.0"),
            _ => {
                println!(
                    "cargo::error=unsupported Metal shader target: target_os={target_os}, target_env={target_env}"
                );
                process::exit(1);
            }
        };

        let sdk = if target_os == "macos" {
            env::var_os("SDKROOT").unwrap_or_else(|| OsString::from(sdk))
        } else {
            OsString::from(sdk)
        };

        let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
        let metallib_output_path = out_dir.join("shaders.metallib");
        let compile = |name: &str, header: Option<&Path>| {
            let shader_path = format!("./src/{name}.metal");
            println!("cargo:rerun-if-changed={shader_path}");

            // The metal compiler records the resolved absolute path of its input
            // unconditionally. Compile a copy staged in OUT_DIR so the recorded
            // location is the build's canonical output directory, never the
            // checkout (corgi rejects artifacts that embed the build path).
            let staged_shader_path = out_dir.join(format!("{name}.metal"));
            std::fs::copy(shader_path, &staged_shader_path).unwrap();

            // When targeting macOS 12+, both `metal` and `metallib` also record
            // their working directory in the metallib. Run them from OUT_DIR so
            // that path isn't the checkout either.
            let air_output_path = out_dir.join(format!("{name}.air"));
            let mut command = Command::new("xcrun");
            command
                .current_dir(&out_dir)
                .arg("-sdk")
                .arg(&sdk)
                .args([
                    "metal",
                    "-gline-tables-only",
                    minimum_version_argument,
                    "-MO",
                    "-c",
                ])
                .arg(&staged_shader_path);
            if let Some(header) = header {
                command.arg("-include").arg(header);
            }
            let output = command.arg("-o").arg(&air_output_path).output().unwrap();
            if !output.status.success() {
                println!(
                    "cargo::error=metal shader compilation failed:\n{}",
                    String::from_utf8_lossy(&output.stderr)
                );
                process::exit(1);
            }
            air_output_path
        };
        let air_output_paths = [
            compile("shaders", Some(header_path)),
            compile("backdrop", None),
        ];

        let output = Command::new("xcrun")
            .current_dir(&out_dir)
            .arg("-sdk")
            .arg(&sdk)
            .arg("metallib")
            .args(&air_output_paths)
            .arg("-o")
            .arg(metallib_output_path)
            .output()
            .unwrap();

        if !output.status.success() {
            println!(
                "cargo::error=metallib compilation failed:\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            process::exit(1);
        }

        // Nothing reads the .air intermediates after this point.
        for air_output_path in &air_output_paths {
            std::fs::remove_file(air_output_path).unwrap();
        }
    }
}
