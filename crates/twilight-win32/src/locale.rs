//! Ordered Windows language preferences and lightweight Win32 localization helpers.

use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

/// Lightweight display language selector for `twilight-win32` (which has no `twilight-core` dependency).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash, Serialize, Deserialize)]
pub enum Win32Locale {
    #[default]
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "en-US")]
    EnUs,
}

impl Win32Locale {
    /// Parses a BCP-47 / settings language tag (`"en"`, `"en-US"`, `"en_US"`, case-insensitive).
    pub fn from_code(code: &str) -> Self {
        let normalized = code.trim().to_ascii_lowercase().replace('_', "-");
        if normalized == "en" || normalized.starts_with("en-") {
            Self::EnUs
        } else {
            Self::ZhCn
        }
    }

    /// Canonical BCP-47 locale tag (`"zh-CN"` or `"en-US"`).
    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// Returns `true` when English (`en-US`) is active.
    pub const fn is_en(self) -> bool {
        matches!(self, Self::EnUs)
    }

    /// Selects a static localized string literal according to `self`.
    pub const fn l(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::ZhCn => zh,
            Self::EnUs => en,
        }
    }

    /// Selects a borrowed localized string slice according to `self`.
    pub fn pick<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::ZhCn => zh,
            Self::EnUs => en,
        }
    }
}

static ACTIVE_WIN32_LOCALE: AtomicU8 = AtomicU8::new(0);

/// Returns the process-wide Win32 integration locale (defaults to [`Win32Locale::ZhCn`]).
pub fn active_locale() -> Win32Locale {
    match ACTIVE_WIN32_LOCALE.load(Ordering::Acquire) {
        1 => Win32Locale::EnUs,
        _ => Win32Locale::ZhCn,
    }
}

/// Updates the process-wide Win32 integration locale for background services & dialogs.
pub fn set_active_locale(locale: Win32Locale) {
    let raw = match locale {
        Win32Locale::ZhCn => 0,
        Win32Locale::EnUs => 1,
    };
    ACTIVE_WIN32_LOCALE.store(raw, Ordering::Release);
}

#[cfg(target_os = "windows")]
pub fn preferred_languages() -> Vec<String> {
    use windows::Win32::Globalization::{
        GetUserDefaultLocaleName, GetUserPreferredUILanguages, MUI_LANGUAGE_NAME,
    };
    use windows::core::PWSTR;

    let mut languages = Vec::new();
    let (mut count, mut length) = (0, 0);
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut length).is_ok()
            && length > 0
        {
            let mut buffer = vec![0u16; length as usize];
            if GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &mut count,
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut length,
            )
            .is_ok()
            {
                languages.extend(
                    buffer
                        .split(|unit| *unit == 0)
                        .filter(|part| !part.is_empty())
                        .map(String::from_utf16_lossy),
                );
            }
        }
        let mut fallback = [0u16; 85];
        let length = GetUserDefaultLocaleName(&mut fallback);
        if length > 1 {
            let value = String::from_utf16_lossy(&fallback[..length as usize - 1]);
            if !languages.contains(&value) {
                languages.push(value);
            }
        }
    }
    languages
}

#[cfg(not(target_os = "windows"))]
pub fn preferred_languages() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_locale_parses_and_selects_strings() {
        assert_eq!(Win32Locale::default(), Win32Locale::ZhCn);
        assert!(!Win32Locale::ZhCn.is_en());
        assert_eq!(Win32Locale::ZhCn.code(), "zh-CN");
        assert_eq!(Win32Locale::from_code("en-US"), Win32Locale::EnUs);
        assert_eq!(Win32Locale::from_code("en_GB"), Win32Locale::EnUs);
        assert_eq!(Win32Locale::from_code("zh-CN"), Win32Locale::ZhCn);
        assert_eq!(Win32Locale::EnUs.l("播放", "Play"), "Play");
        assert_eq!(Win32Locale::ZhCn.l("播放", "Play"), "播放");

        let json = serde_json::to_string(&Win32Locale::EnUs).unwrap();
        assert_eq!(json, "\"en-US\"");
        let back: Win32Locale = serde_json::from_str(&json).unwrap();
        assert_eq!(back, Win32Locale::EnUs);
    }
}
