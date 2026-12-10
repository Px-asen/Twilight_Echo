use std::{os::windows::process::CommandExt,path::PathBuf,process::Command};
fn main()->anyhow::Result<()> {
 let mut args=std::env::args_os().skip(1);let path=PathBuf::from(args.next().ok_or_else(||anyhow::anyhow!("expected new output directory"))?);
 if let Some(phase)=args.next(){return twilight_app::app_controller::wallpaper_probe::layout_phase(path,phase=="set")}
 std::fs::create_dir(&path)?;let canon=path.canonicalize()?;let raw=canon.to_string_lossy();let out=PathBuf::from(raw.strip_prefix(r"\\?\").unwrap_or(&raw));
 for phase in ["set","reopen"]{let s=Command::new(std::env::current_exe()?).arg(&out).arg(phase).creation_flags(0x08000000).status()?;anyhow::ensure!(s.success(),"{phase} failed ({s})");}
 Ok(())
}
