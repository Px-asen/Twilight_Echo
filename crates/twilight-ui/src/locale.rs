//! Lightweight GPUI UI locale state (`UiLocale`, `ActiveLocaleState`) and inline bilingual helpers.

use gpui::BorrowAppContext as _;

/// Active UI display language for `twilight-ui` primitives and workspaces.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum UiLocale {
    #[default]
    ZhCn,
    EnUs,
}

impl UiLocale {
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
}

/// GPUI global storing the active [`UiLocale`] for reactive rendering across views.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct ActiveLocaleState(pub UiLocale);

impl gpui::Global for ActiveLocaleState {}

impl ActiveLocaleState {
    /// Installs `locale` as the global [`ActiveLocaleState`] if not already registered.
    pub fn init_global(cx: &mut gpui::App, locale: UiLocale) {
        if cx.try_global::<Self>().is_none() {
            cx.set_global(Self(locale));
        }
    }

    /// Updates (or initializes) the global [`ActiveLocaleState`] to `locale`.
    pub fn set_global(cx: &mut gpui::App, locale: UiLocale) {
        if cx.try_global::<Self>().is_some() {
            cx.update_global::<Self, _>(|state, _| {
                state.0 = locale;
            });
        } else {
            cx.set_global(Self(locale));
        }
    }

    /// Reads the current global [`UiLocale`], defaulting to [`UiLocale::ZhCn`] when unset.
    pub fn current(cx: &gpui::App) -> UiLocale {
        cx.try_global::<Self>().map(|s| s.0).unwrap_or_default()
    }
}

/// Selects a static localized string literal according to `locale`.
pub const fn l(locale: UiLocale, zh: &'static str, en: &'static str) -> &'static str {
    match locale {
        UiLocale::ZhCn => zh,
        UiLocale::EnUs => en,
    }
}

/// Selects a borrowed localized string slice according to `locale`.
pub fn pick<'a>(locale: UiLocale, zh: &'a str, en: &'a str) -> &'a str {
    match locale {
        UiLocale::ZhCn => zh,
        UiLocale::EnUs => en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_locale_is_zh_cn() {
        assert_eq!(UiLocale::default(), UiLocale::ZhCn);
        assert_eq!(ActiveLocaleState::default().0, UiLocale::ZhCn);
        assert_eq!(UiLocale::ZhCn.code(), "zh-CN");
        assert!(!UiLocale::ZhCn.is_en());
    }

    #[test]
    fn from_code_parses_english_variants_case_insensitively() {
        for raw in ["en", "EN", "en-US", "en-us", "en_US", "EN_us", "  en-GB "] {
            let parsed = UiLocale::from_code(raw);
            assert_eq!(parsed, UiLocale::EnUs, "failed for {raw:?}");
            assert_eq!(parsed.code(), "en-US");
            assert!(parsed.is_en());
        }

        for raw in ["zh-CN", "zh_CN", "zh", "system", "", "ja-JP"] {
            let parsed = UiLocale::from_code(raw);
            assert_eq!(parsed, UiLocale::ZhCn, "failed for {raw:?}");
            assert_eq!(parsed.code(), "zh-CN");
            assert!(!parsed.is_en());
        }
    }

    #[test]
    fn inline_helpers_select_expected_string() {
        assert_eq!(l(UiLocale::ZhCn, "设置", "Settings"), "设置");
        assert_eq!(l(UiLocale::EnUs, "设置", "Settings"), "Settings");

        let zh = String::from("播放");
        let en = String::from("Play");
        assert_eq!(pick(UiLocale::ZhCn, &zh, &en), "播放");
        assert_eq!(pick(UiLocale::EnUs, &zh, &en), "Play");
    }
}
