//! Resolve portable theme handles within the profile's owned asset directories.
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct NativeThemeAssets {
    data: PathBuf,
    backgrounds: Vec<PathBuf>,
    resolved: Mutex<HashMap<String, String>>,
}
impl NativeThemeAssets {
    pub fn new(data: PathBuf, cache: PathBuf, legacy: Option<PathBuf>) -> Self {
        let mut backgrounds = vec![data.join("backgrounds"), cache.join("backgrounds")];
        if let Some(legacy) = legacy {
            backgrounds.push(legacy.join("backgrounds"));
        }
        Self {
            data,
            backgrounds,
            resolved: Mutex::new(HashMap::new()),
        }
    }
    pub fn resolve(&self, source: &str) -> Option<String> {
        if let Some(path) = self.resolved.lock().get(source).cloned() {
            return Some(path);
        }
        let path = if let Some(asset) = source.strip_prefix("theme-asset://asset/") {
            let (profile, relative) = asset.split_once('/')?;
            let profile = decode(profile)?;
            let relative = decode(relative)?;
            if !twilight_theme::assets::is_valid_theme_id(&profile) || !safe_relative(&relative) {
                return None;
            }
            let profile: String = profile
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let relative = relative.strip_prefix("assets/").unwrap_or(&relative);
            let root = self.data.join("theme-assets");
            [root.join(profile), root.join("_staging")]
                .into_iter()
                .find_map(|base| {
                    [base.join(relative), base.join("assets").join(relative)]
                        .into_iter()
                        .find_map(|candidate| owned_file(&root, &candidate))
                })?
        } else if let Some(name) = source
            .strip_prefix("background://")
            .or_else(|| source.strip_prefix("app-background://"))
        {
            let name = decode(name)?;
            if name.is_empty()
                || name.contains(['/', '\\', ':'])
                || matches!(name.as_str(), "." | "..")
            {
                return None;
            }
            self.backgrounds
                .iter()
                .find_map(|base| owned_file(base, &base.join(&name)))?
        } else {
            return Some(source.into());
        };
        let path = path.to_string_lossy().into_owned();
        self.resolved.lock().insert(source.into(), path.clone());
        Some(path)
    }
}
fn owned_file(root: &Path, candidate: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let candidate = candidate.canonicalize().ok()?;
    (candidate.starts_with(root) && candidate.is_file()).then_some(candidate)
}
fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':', '\0'])
        && !path.starts_with('/')
        && path
            .split('/')
            .all(|part| !part.is_empty() && !matches!(part, "." | ".."))
}
fn decode(raw: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(raw.len());
    let mut input = raw.bytes();
    while let Some(value) = input.next() {
        if value == b'%' {
            let a = (input.next()? as char).to_digit(16)?;
            let b = (input.next()? as char).to_digit(16)?;
            bytes.push((a * 16 + b) as u8);
        } else {
            bytes.push(value);
        }
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_theme_handles_resolve_profile_staging_and_background_without_escape() {
        let root = std::env::temp_dir().join(format!(
            "twilight-theme-assets-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("theme-assets/user_test/icons")).unwrap();
        std::fs::create_dir_all(root.join("theme-assets/_staging/icons")).unwrap();
        std::fs::create_dir_all(root.join("backgrounds")).unwrap();
        std::fs::write(root.join("theme-assets/user_test/icons/home.png"), b"image").unwrap();
        std::fs::write(root.join("theme-assets/_staging/icons/new.png"), b"draft").unwrap();
        std::fs::write(root.join("backgrounds/paper.png"), b"background").unwrap();
        let resolver = NativeThemeAssets::new(root.clone(), root.join("cache"), None);
        assert!(
            resolver
                .resolve("theme-asset://asset/user%3Atest/icons/home.png")
                .unwrap()
                .ends_with("home.png")
        );
        assert!(
            resolver
                .resolve("theme-asset://asset/user%3Atest/icons/new.png")
                .unwrap()
                .ends_with("new.png")
        );
        assert!(
            resolver
                .resolve("background://paper.png")
                .unwrap()
                .ends_with("paper.png")
        );
        for invalid in [
            "theme-asset://asset/user%3Atest/../outside.png",
            "theme-asset://asset/user%3Atest/%2e%2e/outside.png",
            "theme-asset://asset/user%3Atest/C%3A/outside.png",
            "theme-asset://asset/user%3Atest/%zz",
            "background://../outside.png",
            "background://%2e%2e%2foutside.png",
        ] {
            assert!(resolver.resolve(invalid).is_none(), "accepted {invalid}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
