//! Portable background handles shared by the main and companion windows.
use super::TwilightRuntime;
use twilight_core::{CoreError, CoreResult};
pub(super) fn pref_path(rt: &TwilightRuntime, name: &str) -> Option<std::path::PathBuf> {
    let name = name
        .strip_prefix("app-background://")
        .or_else(|| name.strip_prefix("background://"))
        .unwrap_or(name);
    if name.is_empty() || name.contains(['/', '\\', ':']) || name == ".." {
        return None;
    }
    [
        rt.app().paths().data_dir.join("backgrounds").join(name),
        rt.app().paths().cache_dir.join("backgrounds").join(name),
    ]
    .into_iter()
    .chain(
        rt.app()
            .paths()
            .legacy_userdata_dir
            .as_ref()
            .map(|p| p.join("backgrounds").join(name)),
    )
    .find(|p| p.is_file())
}
pub(super) fn import_picture(rt: &TwilightRuntime, path: &std::path::Path) -> CoreResult<String> {
    use std::io::{Read, Write};
    let mut input = std::fs::File::open(path)?;
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
        return Err(CoreError::invalid_arg("不支持的背景图片格式"));
    }
    let mut bytes = Vec::new();
    (&mut input)
        .take(20 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 20 * 1024 * 1024 {
        return Err(CoreError::invalid_arg("背景图片过大"));
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
    let (w, h) = reader.into_dimensions().map_err(CoreError::invalid_arg)?;
    if u64::from(w) * u64::from(h) > 64000000 {
        return Err(CoreError::invalid_arg("背景图片尺寸过大"));
    }
    image::load_from_memory(&bytes).map_err(CoreError::invalid_arg)?;
    let dir = rt.app().paths().data_dir.join("backgrounds");
    std::fs::create_dir_all(&dir)?;
    let name = twilight_core::onboarding::background_filename(&bytes, &ext);
    let target = dir.join(&name);
    if !target.is_file() {
        let mut f = tempfile::NamedTempFile::new_in(&dir)?;
        f.write_all(&bytes)?;
        f.as_file().sync_all()?;
        match f.persist_noclobber(&target) {
            Ok(_) => {}
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists && target.is_file() => {}
            Err(e) => return Err(e.error.into()),
        }
    }
    Ok(format!("background://{name}"))
}
