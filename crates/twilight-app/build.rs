//! Windows development-runtime staging for the native audio engine.
//!
//! `tae-sys` uses Windows `raw-dylib` linking, so `twilight-audio-engine.dll`
//! is resolved by the loader before Rust `main` runs. Keeping the DLL only in
//! the repository's `resources/audio-engine` directory therefore makes a
//! freshly built executable fail before it can show an application error.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn copy_if_changed(source: &Path, destination: &Path) -> io::Result<()> {
    // An already running application may hold these DLLs open. Leave identical
    // files alone; replacing a changed, loaded DLL must still report the error.
    if destination.is_file()
        && fs::metadata(source)?.len() == fs::metadata(destination)?.len()
        && fs::read(source)? == fs::read(destination)?
    {
        return Ok(());
    }
    fs::copy(source, destination)?;
    Ok(())
}

fn copy_tree(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let destination_path = destination.join(entry.file_name());
        if source_path.is_dir() {
            copy_tree(&source_path, &destination_path)?;
        } else {
            copy_if_changed(&source_path, &destination_path)?;
        }
    }
    Ok(())
}

fn stage_windows_audio_runtime(source: &Path, profile_dir: &Path) -> io::Result<()> {
    if !source.join("twilight-audio-engine.dll").is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "audio runtime DLL is missing from {}; stage the native Windows audio build before building the desktop app",
                source.display()
            ),
        ));
    }

    let resource_destination = profile_dir.join("resources/audio-engine");
    copy_tree(source, &resource_destination)?;

    // Native AutoMix resolves its model files relative to the loaded DLL.
    if source.join("automix-native").is_dir() {
        copy_tree(
            &source.join("automix-native"),
            &profile_dir.join("automix-native"),
        )?;
    }

    // raw-dylib resolution searches the executable directory first. Copy all
    // PE runtime DLLs and helper EXEs there as well, so both `cargo run` and a
    // direct launch of target/<profile>/twilight-echo-gpui.exe work.
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        if !path.is_file() || !matches!(extension.to_ascii_lowercase().as_str(), "dll" | "exe") {
            continue;
        }
        copy_if_changed(&path, &profile_dir.join(entry.file_name()))?;
    }
    Ok(())
}

fn cargo_profile_dir(out_dir: &Path) -> io::Result<&Path> {
    // Support Cargo layouts with either build/<package>-<hash>/out or
    // build/<package>/<hash>/out, including custom target directories.
    out_dir
        .ancestors()
        .find(|ancestor| ancestor.file_name().is_some_and(|name| name == "build"))
        .and_then(Path::parent)
        .ok_or_else(|| {
            io::Error::other(format!(
                "cannot resolve Cargo profile directory from {}",
                out_dir.display()
            ))
        })
}

// The runtime-staging integration test includes this file to exercise the helpers.
#[cfg(not(test))]
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../resources/audio-engine");
    println!("cargo:rerun-if-changed=../../resources/font/OFL-Inter.txt");
    println!("cargo:rerun-if-changed=../../resources/font/OFL-SpaceGrotesk.txt");
    println!("cargo:rerun-if-changed=../../resources/font/misans/LICENSE");
    println!("cargo:rerun-if-changed=../../resources/font/PrimeIcons-LICENSE");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(windows)]
        {
            println!("cargo:rerun-if-changed=../../build/icon.ico");
            println!("cargo:rerun-if-changed=app-icon.rc");
            let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
            fs::write(out.join("nova-version.h"), format!(
                "#define TE_VERSION {},{},{},0\n#define TE_VERSION_STRING \"{}\"\n",
                env!("CARGO_PKG_VERSION_MAJOR"), env!("CARGO_PKG_VERSION_MINOR"),
                env!("CARGO_PKG_VERSION_PATCH"), env!("CARGO_PKG_VERSION"),
            )).expect("generate desktop version resource");
            embed_resource::compile_for("app-icon.rc", ["twilight-echo-gpui"], embed_resource::NONE)
                .manifest_required()
                .expect("embed the desktop icon and version");
        }
        // GPUI builds the element tree recursively on the entry thread. The
        // default 1 MiB reserve is exhausted by the release profile's inlined
        // frames before the first window is shown, which kills the process with
        // STATUS_STACK_OVERFLOW (0xC00000FD) and no report. Helper binaries and
        // visual tests already run GPUI on 16 MiB threads; the desktop
        // executable keeps the main thread and gets an explicit reserve instead.
        println!("cargo:rustc-link-arg-bins=/STACK:33554432");

        let manifest_dir =
            PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
        let source = manifest_dir.join("../../resources/audio-engine");
        // Keep source-only checks usable before the separately built native
        // runtime is staged. Such an executable cannot be launched or shipped.
        if !source.join("twilight-audio-engine.dll").is_file() {
            println!(
                "cargo:warning=resources/audio-engine/twilight-audio-engine.dll is missing; stage the native audio runtime and rebuild before launching or packaging the desktop executable"
            );
            return;
        }
        let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
        let profile_dir = cargo_profile_dir(&out_dir).expect("Cargo profile directory");
        let font_licenses = profile_dir.join("resources/font/licenses");
        fs::create_dir_all(&font_licenses).expect("create font license directory");
        for (source, name) in [
            ("../../resources/font/OFL-Inter.txt", "Inter-OFL.txt"),
            ("../../resources/font/OFL-SpaceGrotesk.txt", "SpaceGrotesk-OFL.txt"),
            (
                "../../resources/font/PrimeIcons-LICENSE",
                "PrimeIcons-MIT.txt",
            ),
            (
                "../../resources/font/misans/LICENSE",
                "MiSans-Apache-2.0.txt",
            ),
        ] {
            copy_if_changed(&manifest_dir.join(source), &font_licenses.join(name))
                .expect("stage embedded font license");
        }
        stage_windows_audio_runtime(&source, profile_dir)
            .expect("failed to stage resources/audio-engine for Windows");
        // Recreate a removed runtime file on the next build, even if source code
        // and the native source payload have not changed.
        for name in ["twilight-audio-engine.dll", "libtwilight-soxr.dll"] {
            println!(
                "cargo:rerun-if-changed={}",
                profile_dir.join(name).display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = env::temp_dir().join(format!(
                "twilight-runtime-staging-{}-{stamp}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn resolves_both_cargo_build_layouts_and_target_triples() {
        for (out, expected) in [
            (
                "target/release/build/twilight-app-abc/out",
                "target/release",
            ),
            ("target/debug/build/twilight-app/abc/out", "target/debug"),
            (
                "custom/x86_64-pc-windows-msvc/release/build/twilight-app/abc/out",
                "custom/x86_64-pc-windows-msvc/release",
            ),
        ] {
            assert_eq!(
                cargo_profile_dir(Path::new(out)).unwrap(),
                Path::new(expected)
            );
        }
        assert!(cargo_profile_dir(Path::new("target/release/out")).is_err());
    }

    #[test]
    fn stages_dll_dependencies_helpers_and_module_relative_models() {
        let fixture = Fixture::new();
        let source = fixture.0.join("source");
        let destination = fixture.0.join("release");
        fs::create_dir_all(source.join("automix-native")).unwrap();
        fs::create_dir_all(source.join("licenses")).unwrap();
        for name in [
            "twilight-audio-engine.dll",
            "libtwilight-soxr.dll",
            "vcruntime140.dll",
            "twilight-vst3-host.exe",
        ] {
            fs::write(source.join(name), name).unwrap();
        }
        fs::write(source.join("automix-native/manifest.json"), "models").unwrap();
        fs::write(source.join("licenses/LICENSE.txt"), "license").unwrap();
        stage_windows_audio_runtime(&source, &destination).unwrap();
        assert_eq!(
            fs::read(destination.join("twilight-audio-engine.dll")).unwrap(),
            b"twilight-audio-engine.dll"
        );
        assert!(destination.join("libtwilight-soxr.dll").is_file());
        assert!(destination.join("vcruntime140.dll").is_file());
        assert!(destination.join("twilight-vst3-host.exe").is_file());
        assert_eq!(
            fs::read(destination.join("automix-native/manifest.json")).unwrap(),
            b"models"
        );
        assert!(
            destination
                .join("resources/audio-engine/licenses/LICENSE.txt")
                .is_file()
        );

        #[cfg(windows)]
        let locked = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(destination.join("twilight-audio-engine.dll"))
                .unwrap()
        };
        stage_windows_audio_runtime(&source, &destination).unwrap();
        #[cfg(windows)]
        drop(locked);
        fs::write(source.join("twilight-audio-engine.dll"), "updated").unwrap();
        stage_windows_audio_runtime(&source, &destination).unwrap();
        assert_eq!(
            fs::read(destination.join("twilight-audio-engine.dll")).unwrap(),
            b"updated"
        );
        fs::remove_file(destination.join("libtwilight-soxr.dll")).unwrap();
        stage_windows_audio_runtime(&source, &destination).unwrap();
        assert!(destination.join("libtwilight-soxr.dll").is_file());
    }

    #[test]
    fn missing_engine_fails_before_creating_a_delivery_directory() {
        let fixture = Fixture::new();
        let destination = fixture.0.join("release");
        let error = stage_windows_audio_runtime(&fixture.0, &destination).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(!destination.exists());
    }
}
