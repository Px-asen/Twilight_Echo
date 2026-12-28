use anyhow::Context as _;
use std::path::{Path, PathBuf};

const APP: &str = "TwilightEchoGPUI";

pub(crate) fn directories() -> anyhow::Result<(PathBuf, PathBuf)> {
    resolve(
        cfg!(target_os = "macos"),
        std::env::home_dir().as_deref(),
        std::env::var_os("XDG_DATA_HOME").as_deref().map(Path::new),
        std::env::var_os("XDG_CACHE_HOME").as_deref().map(Path::new),
    )
}

fn resolve(
    mac: bool,
    home: Option<&Path>,
    data: Option<&Path>,
    cache: Option<&Path>,
) -> anyhow::Result<(PathBuf, PathBuf)> {
    let under_home = |relative: &str| {
        home.filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(relative))
            .context("Cannot locate the user home directory. Set TWILIGHT_GPUI_PROFILE to a private directory.")
    };
    let xdg = |value: Option<&Path>, default: &str| {
        value
            .filter(|dir| dir.is_absolute())
            .map_or_else(|| under_home(default), |dir| Ok(dir.to_owned()))
    };
    let (data, cache) = if mac {
        (
            under_home("Library/Application Support")?,
            under_home("Library/Caches")?,
        )
    } else {
        (xdg(data, ".local/share")?, xdg(cache, ".cache")?)
    };
    Ok((data.join(APP), cache.join(APP)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_ignores_relative_and_empty_overrides() {
        let home = Path::new("/home/artist");
        let dirs = resolve(false, Some(home), Some(Path::new(".")), Some(Path::new(""))).unwrap();
        assert_eq!(dirs.0, home.join(".local/share/TwilightEchoGPUI"));
        assert_eq!(dirs.1, home.join(".cache/TwilightEchoGPUI"));
        let dirs = resolve(
            false,
            None,
            Some(Path::new("/data")),
            Some(Path::new("/cache")),
        )
        .unwrap();
        assert_eq!(dirs.0, Path::new("/data/TwilightEchoGPUI"));
        assert_eq!(dirs.1, Path::new("/cache/TwilightEchoGPUI"));
        assert!(resolve(false, None, None, None).is_err());
    }

    #[test]
    fn apple_uses_library_even_when_xdg_is_set() {
        let home = Path::new("/Users/artist");
        let dirs = resolve(true, Some(home), Some(Path::new("/xdg")), None).unwrap();
        assert_eq!(
            dirs.0,
            home.join("Library/Application Support/TwilightEchoGPUI")
        );
        assert_eq!(dirs.1, home.join("Library/Caches/TwilightEchoGPUI"));
        assert!(resolve(true, Some(Path::new("")), None, None).is_err());
    }
}
