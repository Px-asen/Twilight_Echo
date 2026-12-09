//! Automatically builds the out-of-process `twilight-audio-host` binary in an
//! isolated `--target-dir` (preventing Cargo `.cargo-lock` deadlocks) and stages
//! it alongside the profile build output.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

fn cargo_profile_dir(out_dir: &Path) -> io::Result<&Path> {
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

enum StagingOutcome {
    Staged,
    FallbackToBuilt,
}

fn is_windows_file_lock_error(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(32 | 5))
}

fn copy_if_changed(source: &Path, destination: &Path) -> io::Result<StagingOutcome> {
    if destination.is_file()
        && fs::metadata(source)?.len() == fs::metadata(destination)?.len()
        && fs::read(source)? == fs::read(destination)?
    {
        return Ok(StagingOutcome::Staged);
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::copy(source, destination) {
        Ok(_) => Ok(StagingOutcome::Staged),
        Err(err) if destination.is_file() && is_windows_file_lock_error(&err) => {
            // If `twilight-audio-host.exe` is currently running, try Windows rename-aside first.
            let old_exe = destination.with_extension("exe.old");
            let _ = fs::remove_file(&old_exe);
            if fs::rename(destination, &old_exe).is_ok() {
                match fs::copy(source, destination) {
                    Ok(_) => {
                        let _ = fs::remove_file(&old_exe);
                        return Ok(StagingOutcome::Staged);
                    }
                    Err(copy_err) if is_windows_file_lock_error(&copy_err) => {
                        let _ = fs::rename(&old_exe, destination);
                    }
                    Err(copy_err) => {
                        let _ = fs::rename(&old_exe, destination);
                        return Err(copy_err);
                    }
                }
            }
            // Active process still locks `staged_exe`: avoid panicking and fall back to `built_exe`.
            Ok(StagingOutcome::FallbackToBuilt)
        }
        Err(err) => Err(err),
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=src");

    if env::var_os("TAE_SKIP_HOST_BUILD").is_some() {
        return;
    }

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let profile_dir = cargo_profile_dir(&out_dir).expect("Cargo profile directory");
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    let target = env::var("TARGET").unwrap_or_default();
    let host = env::var("HOST").unwrap_or_default();
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let exe_name = if target_os == "windows" {
        "twilight-audio-host.exe"
    } else {
        "twilight-audio-host"
    };

    // Deterministic profile-level target dir isolates nested `.cargo-lock` from the outer
    // workspace while preventing binary churn across multiple `OUT_DIR` hashes.
    let host_target_dir = profile_dir.join("audio-host-target");
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());

    let mut cmd = Command::new(&cargo);
    cmd.arg("build")
        .arg("--manifest-path")
        .arg(manifest_dir.join("Cargo.toml"))
        .arg("--bin")
        .arg("twilight-audio-host")
        .arg("--target-dir")
        .arg(&host_target_dir)
        .arg("--locked")
        .arg("--offline");
    let profile_subdir = match profile.as_str() {
        "debug" | "dev" => {
            cmd.arg("--profile").arg("dev");
            "debug"
        }
        "release" => {
            cmd.arg("--release");
            "release"
        }
        custom => {
            cmd.arg("--profile").arg(custom);
            custom
        }
    };
    let cross_target = !target.is_empty() && !host.is_empty() && target != host;
    if cross_target {
        cmd.arg("--target").arg(&target);
    }

    cmd.env("TAE_SKIP_HOST_BUILD", "1");
    cmd.env_remove("RUSTC_WORKSPACE_WRAPPER");
    cmd.env_remove("RUSTC_WRAPPER");
    cmd.env_remove("CLIPPY_ARGS");
    cmd.env_remove("CARGO_MAKEFLAGS");

    let status = cmd.status().expect("spawn cargo build for twilight-audio-host");
    if !status.success() {
        panic!("failed to build twilight-audio-host binary (status={status})");
    }

    let built_exe = if cross_target {
        host_target_dir
            .join(&target)
            .join(profile_subdir)
            .join(exe_name)
    } else {
        host_target_dir.join(profile_subdir).join(exe_name)
    };
    if !built_exe.is_file() {
        panic!(
            "twilight-audio-host binary missing after build at {}",
            built_exe.display()
        );
    }

    let staged_exe = profile_dir.join(exe_name);
    let env_exe = match copy_if_changed(&built_exe, &staged_exe)
        .expect("copy twilight-audio-host to profile dir")
    {
        StagingOutcome::Staged => staged_exe,
        StagingOutcome::FallbackToBuilt => built_exe,
    };

    println!("cargo:rustc-env=TAE_HOST_EXE_BUILT={}", env_exe.display());
}
